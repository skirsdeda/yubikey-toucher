#!/usr/bin/env python3
"""Render a schematic, compact its peripheral groups, and strictly reroute it."""

from __future__ import annotations

import argparse
import math
from dataclasses import replace
from itertools import combinations
from pathlib import Path

from schematic_txt.layout import EFFORT_LEVELS, config_for_effort, layout_schematic
from schematic_txt.layout.config import LayoutConfig
from schematic_txt.layout.engine import _emit, _Placed, _spread
from schematic_txt.layout.labels import place_net_labels
from schematic_txt.layout.netlist import NetInfo, Netlist, Terminal, build_netlist
from schematic_txt.layout.placement import PartModel
from schematic_txt.layout.router import RNet, Router, RTerminal
from schematic_txt.layout.shapes import GRID, VEC, Shape, with_tags
from schematic_txt.models import Point, Schematic, WireJunction
from schematic_txt.parser import parse_schematic
from schematic_txt.svg import render_svg

Pos = tuple[int, int]
Box = tuple[float, float, float, float]
PlacementNet = tuple[float, list[Terminal]]
Span = tuple[float, list[Pos], list[Pos]]
DIR_INDEX = {(1, 0): 0, (0, 1): 1, (-1, 0): 2, (0, -1): 3}

# Placement policy only: coordinates, routes, and clearances are computed.
OLED_GROUP = ("OLED", "C2", "C1")
COMPACT_GROUPS = (
    ("R9", "D9"),
    ("R5", "SW1"),
    ("R6", "SW2"),
    ("R7", "SW3"),
    ("R8", "SW4"),
    OLED_GROUP,
)
LABELED_NETS = frozenset({"I2C_SDA", "I2C_SCL"})
GAP = 2


def footprint(placed: _Placed, component: str) -> tuple[int, int, int, int]:
    x, y = placed.pos[component]
    f = placed.shape[component].footprint
    return x + f[0], y + f[1], x + f[2], y + f[3]


def placement_nets(nl: Netlist, groups: list[tuple[str, ...]]) -> list[PlacementNet]:
    # A labeled bus is a placement hint, not a wire competing for routing space.
    nets = [(0.2 if info.name in LABELED_NETS else info.factor, info.terminals) for info in nl.nets]
    for group in groups:
        # Restore power-pin proximity locally, not across the entire supply rail.
        tagged = [term for term in nl.symbol_pins if term[0] in group]
        for a, b in combinations(tagged, 2):
            if a[0] != b[0] and nl.symbol_pins[a] == nl.symbol_pins[b]:
                nets.append((1.0, [a, b]))
        for info in nl.nets:
            local = [term for term in info.terminals if term[0] in group]
            if len(local) >= 2:
                nets.append((1.0, local))
    return nets


def axis_moves(
    axis: int, spans: list[Span], blocked: list[tuple[int, int, int, int]]
) -> list[tuple[float, int]]:
    # Between pin alignments and clearance boundaries the cost is linear,
    # so an optimum always exists at a boundary (or at the current position).
    shifts = {0}
    for box in blocked:
        shifts.update((box[axis], box[axis + 2]))
    intervals = []
    for weight, moving, fixed in spans:
        a = [p[axis] for p in moving]
        b = [p[axis] for p in fixed]
        lo, hi = sorted((min(b) - min(a), max(b) - max(a)))
        shifts.update((lo, hi))
        intervals.append((weight, lo, hi))

    def cost(d: int) -> float:
        return sum(w * max(lo - d, 0, d - hi) for w, lo, hi in intervals)

    baseline = cost(0)
    moves = [(cost(d) - baseline, d) for d in shifts]
    return sorted(moves, key=lambda move: (move[0], abs(move[1]), move[1]))


def move_group(placed: _Placed, group: tuple[str, ...], nets: list[PlacementNet]) -> bool:
    moving = [footprint(placed, c) for c in group]
    fixed = [footprint(placed, c) for c in placed.pos if c not in group]
    if not fixed:
        return False
    # Each rectangle excludes translations that would violate a pair's clearance.
    blocked = [
        (bx0 - ax1 - GAP, by0 - ay1 - GAP, bx1 - ax0 + GAP, by1 - ay0 + GAP)
        for ax0, ay0, ax1, ay1 in moving
        for bx0, by0, bx1, by1 in fixed
    ]
    # Score the drawing's width and height just like the span of a net.
    spans: list[Span] = [
        (
            1.0,
            [corner for box in moving for corner in (box[:2], box[2:])],
            [corner for box in fixed for corner in (box[:2], box[2:])],
        )
    ]
    for weight, terminals in nets:
        inside, outside = [], []
        for component, pin_id in terminals:
            x, y = placed.pos[component]
            shape = placed.shape[component]
            pin = shape.pins[pin_id]
            # Wires must leave a terminal in its outward direction before turning.
            vx, vy = (0, 0) if pin_id in shape.tags else VEC[pin.side]
            points = inside if component in group else outside
            points.append((x + pin.tx + vx, y + pin.ty + vy))
        if inside and outside:
            spans.append((weight, inside, outside))

    xs = axis_moves(0, spans, blocked)
    ys = axis_moves(1, spans, blocked)
    # A newly assembled group may need to move even if the span increases.
    overlaps = any(x0 < 0 < x1 and y0 < 0 < y1 for x0, y0, x1, y1 in blocked)
    best = math.inf if overlaps else 0.0
    shift = (0, 0)
    for x_cost, dx in xs:
        if x_cost + ys[0][0] >= best - 1e-9:
            break
        for y_cost, dy in ys:
            if x_cost + y_cost >= best - 1e-9:
                break
            if any(x0 < dx < x1 and y0 < dy < y1 for x0, y0, x1, y1 in blocked):
                continue
            best = x_cost + y_cost
            shift = (dx, dy)
            break
    if shift == (0, 0):
        return False
    for component in group:
        x, y = placed.pos[component]
        placed.pos[component] = (x + shift[0], y + shift[1])
    return True


def place_oled(schematic: Schematic, nl: Netlist, placed: _Placed) -> bool:
    if not all(c in placed.pos for c in OLED_GROUP):
        return False
    oled, *caps = OLED_GROUP
    if any(schematic.components[c].kind != "capacitor" for c in caps):
        return False
    rails = []
    for pin, leg in (("VCC", "1"), ("GND", "2")):
        terms = [(oled, pin)] + [(c, leg) for c in caps]
        name = nl.symbol_pins.get((oled, pin))
        if not name or any(nl.symbol_pins.get(t) != name for t in terms):
            return False
        rails.append((name, terms))

    shape = placed.shape[oled]
    vcc, gnd = shape.pins["VCC"], shape.pins["GND"]
    dx, _ = VEC[vcc.side]
    if not dx or gnd.side != vcc.side or gnd.ty <= vcc.ty:
        return False

    # Only these terminals share wires. Other users of each rail keep their tags.
    for name, terms in rails:
        info = NetInfo(name, len(nl.nets), terms, rail=True, factor=1.0, parts=OLED_GROUP)
        nl.nets.append(info)
        nl.by_name[name] = info
        for term in terms:
            del nl.symbol_pins[term]
            nl.pin_net[term] = info.index
            nl.part_nets[term[0]].append(info.index)

    x, y = placed.pos[oled]
    edge = x + vcc.tx
    for c in caps:
        cap = PartModel(schematic.components[c]).shape(1)
        placed.shape[c] = cap
        placed.var[c] = 1
        left, _, right, _ = cap.footprint
        cx = edge + dx * GAP - (left if dx > 0 else right)
        placed.pos[c] = (cx, y + vcc.ty + 1)
        edge = cx + (right if dx > 0 else left)

    # Leave one outward routing step above and below the capacitor symbol.
    row = vcc.ty + placed.shape[caps[0]].h + 2
    pins = dict(shape.pins, GND=replace(gnd, ty=row, ly=row))
    tags = {pid: tag for pid, tag in shape.tags.items() if pid not in ("VCC", "GND")}
    placed.shape[oled] = replace(shape, h=max(shape.h, row + 1), pins=pins, tags=tags)

    # Reserve the tags beyond the last tap, leaving the tap itself routable.
    last = caps[-1]
    cap = placed.shape[last]
    anchors = {
        leg: replace(p, tx=p.tx + dx, ty=p.ty + VEC[p.side][1], side=vcc.side)
        for leg, p in cap.pins.items()
    }
    names = {terms[-1][1]: name for name, terms in rails}
    tagged = with_tags(replace(cap, pins=anchors), schematic.components[last], names)
    placed.shape[last] = replace(cap, tags=tagged.tags)
    return True


def compact(
    placed: _Placed, nl: Netlist, group_names: tuple[tuple[str, ...], ...], rigid: tuple[str, ...] = ()
) -> None:
    groups = [tuple(c for c in group if c in placed.pos) for group in group_names]
    groups = [group for group in groups if group]
    nets = placement_nets(nl, groups)
    moves: list[tuple[str, ...]] = [(c,) for group in groups if group != rigid for c in group]
    moves.extend(group for group in groups if len(group) > 1)
    for _ in range(150):
        changed = False
        for group in moves:
            if move_group(placed, group, nets):
                changed = True
        if not changed:
            break


def recover_placement(schematic: Schematic, nl: Netlist) -> _Placed:
    pos: dict[str, Pos] = {}
    shapes: dict[str, Shape] = {}
    variants: dict[str, int] = {}
    ports_by_component: dict[str, tuple] = {}
    for component_id, component in schematic.components.items():
        model = PartModel(component, nl.symbols_of(component_id))
        gx = round(component.x / GRID)
        gy = round(component.y / GRID)
        ports = tuple(
            (pin_id, component.pins[pin_id].side)
            for pin_id in sorted(
                model.free,
                key=lambda pin_id: (
                    component.pins[pin_id].side.value,
                    component.pins[pin_id].order,
                ),
            )
        )
        matched = False
        for variant in model.variants:
            shape = model.shape(variant, ports)
            if all(
                component.pins[pin_id].side == shape.pins[pin_id].side
                and abs(component.pins[pin_id].position.x / GRID - (gx + shape.pins[pin_id].tx)) < 1e-6
                and abs(component.pins[pin_id].position.y / GRID - (gy + shape.pins[pin_id].ty)) < 1e-6
                for pin_id in component.pins
            ):
                pos[component_id] = (gx, gy)
                shapes[component_id] = shape
                variants[component_id] = variant
                if model.free:
                    ports_by_component[component_id] = ports
                matched = True
                break
        if not matched:
            raise ValueError(f"Could not recover placed shape for {component_id}")
    return _Placed(pos, shapes, 0.0, variants, ports_by_component)


def strict_route(schematic: Schematic, nl: Netlist, placed: _Placed, cfg: LayoutConfig) -> Router:
    feet = [footprint(placed, component) for component in placed.pos]
    margin = 10
    ox = min(f[0] for f in feet) - margin
    oy = min(f[1] for f in feet) - margin
    width = max(f[2] for f in feet) + margin - ox + 1
    height = max(f[3] for f in feet) + margin - oy + 1
    router = Router(width, height, ox, oy, cfg.weights)
    for component, (x, y) in placed.pos.items():
        shape = placed.shape[component]
        router.block_rect(x, y, x + shape.w, y + shape.h)
        for x0, y0, x1, y1 in shape.text:
            # A pin caption can sit entirely between two grid lines.
            if math.ceil(x0) > x1:
                x0, x1 = math.floor(x0), math.ceil(x1)
            if math.ceil(y0) > y1:
                y0, y1 = math.floor(y0), math.ceil(y1)
            router.text_rect(x + x0, y + y0, x + x1, y + y1)
        for tag in shape.tags.values():
            box = tag.box
            router.block_rect(
                math.ceil(x + box[0]),
                math.ceil(y + box[1]),
                math.floor(x + box[2]),
                math.floor(y + box[3]),
            )
    for component, (x, y) in placed.pos.items():
        for pin_id, pin in placed.shape[component].pins.items():
            net = nl.pin_net.get((component, pin_id), -2)
            router.add_pin(x + pin.tx, y + pin.ty, DIR_INDEX[VEC[pin.side]], net)
    for info in nl.nets:
        terminals = []
        for component, pin_id in info.terminals:
            x, y = placed.pos[component]
            pin = placed.shape[component].pins[pin_id]
            terminals.append(RTerminal(component, pin_id, x + pin.tx, y + pin.ty, DIR_INDEX[VEC[pin.side]]))
        router.nets.append(RNet(info.index, info.name, info.factor, info.rail, terminals, bundle=info.bundle))
    router.route_all(cfg.reroute_passes, repair=True)
    return router


def route_with_room(schematic: Schematic, nl: Netlist, placed: _Placed, cfg: LayoutConfig) -> Router:
    best: tuple[tuple[int, int, float], Router, dict[str, Pos]] | None = None
    for attempt in range(10):
        print(f"strict routing attempt {attempt + 1}/10", flush=True)
        router = strict_route(schematic, nl, placed, cfg)
        if all(net.routed for net in router.nets):
            return router
        score = (
            sum(not net.routed for net in router.nets),
            sum(len(net.failed_terms) for net in router.nets),
            sum(router.net_cost(net) for net in router.nets),
        )
        if best is None or score < best[0]:
            best = (score, router, dict(placed.pos))
        _spread(placed, 1)
    assert best is not None
    _, router, best_pos = best
    placed.pos = best_pos
    open_nets = [net.name for net in router.nets if not net.routed]
    print(f"warning: rendering best effort with open nets: {', '.join(open_nets)}", flush=True)
    return router


def segment_hits_box(start: tuple[float, float], end: tuple[float, float], box: Box) -> bool:
    x0, y0, x1, y1 = box
    if start[1] == end[1]:
        lo, hi = sorted((start[0], end[0]))
        return y0 <= start[1] <= y1 and max(lo, x0) <= min(hi, x1)
    if start[0] == end[0]:
        lo, hi = sorted((start[1], end[1]))
        return x0 <= start[0] <= x1 and max(lo, y0) <= min(hi, y1)
    raise ValueError("Non-orthogonal wire segment")


def validate(schematic: Schematic, placed: _Placed) -> None:
    obstacles: list[tuple[str, Box]] = []
    for component, part in schematic.components.items():
        x, y = part.x, part.y
        # Pins on the body outline are legal wire endpoints. Inset by one pixel.
        obstacles.append((f"{component} body", (x + 1, y + 1, x + part.width - 1, y + part.height - 1)))
        for x0, y0, x1, y1 in placed.shape[component].text:
            box = (x + x0 * GRID, y + y0 * GRID, x + x1 * GRID, y + y1 * GRID)
            obstacles.append((f"{component} label", box))
    obstacles.extend((f"{tag.component_id} net tag", tag.box) for tag in schematic.net_tags)
    for wire in schematic.wires:
        start = wire.start.as_tuple()
        end = wire.end.as_tuple()
        for name, box in obstacles:
            if segment_hits_box(start, end, box):
                raise ValueError(f"{wire.net_name} crosses {name} at {box}")
    for label in schematic.labels:
        box = (label.x, label.y - 9, label.x + label.width, label.y + 2)
        for name, obstacle in obstacles:
            if (
                box[0] < obstacle[2]
                and obstacle[0] < box[2]
                and box[1] < obstacle[3]
                and obstacle[1] < box[3]
            ):
                raise ValueError(f"{label.text} label overlaps {name}")
        for wire in schematic.wires:
            if segment_hits_box(wire.start.as_tuple(), wire.end.as_tuple(), box):
                raise ValueError(f"{wire.net_name} crosses net label {label.text}")


def emit(schematic: Schematic, nl: Netlist, placed: _Placed, router: Router, cfg: LayoutConfig) -> None:
    _emit(schematic, nl, placed, router)
    tagged_rails = set()
    for tag in schematic.net_tags:
        if (tag.component_id, tag.pin_id) in nl.pin_net:
            # The stub continues the rail at the tap, not at the capacitor pin.
            tag.terminal = Point(tag.terminal.x, tag.stub_end.y)
            schematic.junctions.append(WireJunction(tag.terminal, net_name=tag.net_name))
            tagged_rails.add(tag.net_name)
    if not cfg.net_labels:
        return
    saved = {
        component_id: (component.x, component.y, component.width, component.height)
        for component_id, component in schematic.components.items()
    }
    for component_id, component in schematic.components.items():
        x0, y0, x1, y1 = footprint(placed, component_id)
        component.x = x0 * GRID
        component.y = y0 * GRID
        component.width = (x1 - x0) * GRID
        component.height = (y1 - y0) * GRID
    place_net_labels(schematic)
    schematic.labels = [label for label in schematic.labels if label.net_name not in tagged_rails]
    for component_id, component in schematic.components.items():
        component.x, component.y, component.width, component.height = saved[component_id]


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "source",
        nargs="?",
        type=Path,
        default=Path("schematic.txt"),
        help="schematic description (default: schematic.txt)",
    )
    parser.add_argument(
        "-o",
        "--output",
        type=Path,
        default=Path("schematic.svg"),
        help="output SVG (default: schematic.svg)",
    )
    parser.add_argument("--effort", choices=EFFORT_LEVELS, default="thorough")
    return parser.parse_args()


def main() -> None:
    args = parse_args()
    schematic = parse_schematic(args.source.read_text(encoding="utf-8"))
    cfg = config_for_effort(args.effort)
    cfg.weights.text = 50.0
    layout_schematic(schematic, cfg)
    print("base layout complete", flush=True)
    power_tags = {tag.net_name for tag in schematic.net_tags}
    nl = build_netlist(schematic, cfg.weights, symbols=power_tags | LABELED_NETS)
    placement_nl = build_netlist(schematic, cfg.weights, symbols=power_tags)
    placed = recover_placement(schematic, nl)
    rigid = OLED_GROUP if place_oled(schematic, nl, placed) else ()
    compact(placed, placement_nl, COMPACT_GROUPS, rigid=rigid)
    print("placement compacted", flush=True)
    router = route_with_room(schematic, nl, placed, cfg)
    emit(schematic, nl, placed, router, cfg)
    validate(schematic, placed)
    svg = render_svg(schematic, theme="light", base_dir=args.source.parent)
    svg = svg.replace("<svg ", '<svg data-postprocessed="compact-v3" ', 1)
    output = args.output or args.source.with_suffix(".svg")
    output.write_text(svg, encoding="utf-8")
    print(f"wrote {output}")


if __name__ == "__main__":
    main()
