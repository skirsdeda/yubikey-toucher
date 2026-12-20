import unittest

from schematic_txt.layout.config import LayoutConfig
from schematic_txt.layout.engine import _Placed
from schematic_txt.layout.netlist import build_netlist
from schematic_txt.layout.placement import PartModel
from schematic_txt.parser import parse_schematic

from scripts.render_schematic import (
    COMPACT_GROUPS,
    GAP,
    OLED_GROUP,
    compact,
    emit,
    footprint,
    place_oled,
    strict_route,
    validate,
)


def place(source, positions, variants):
    schematic = parse_schematic(source)
    nl = build_netlist(schematic, LayoutConfig().weights, symbols={"3V3", "GND"})
    shapes = {
        name: PartModel(part, nl.symbols_of(name)).shape(variants.get(name, 0))
        for name, part in schematic.components.items()
    }
    placed = _Placed(positions, shapes, 0.0)
    compact(placed, nl, COMPACT_GROUPS)
    return placed


def pin(placed, component, name):
    x, y = placed.pos[component]
    terminal = placed.shape[component].pins[name]
    return x + terminal.tx, y + terminal.ty


class CompactTest(unittest.TestCase):
    def test_distant_led_pair_follows_gpio_row(self):
        for pins in ("GPIO23, A, B, C, D, E", "A, B, C, D, E, GPIO23"):
            with self.subTest(pins=pins):
                placed = place(
                    f"""
MCU: controller
  right: {pins}
R9: resistor 2.2k
D9: led red limit
MCU.GPIO23 -> R9.1 : LIMIT_LED
R9.2 -> D9.A : LIMIT_LED_A
""",
                    {"MCU": (10, 20), "R9": (50, 90), "D9": (55, 90)},
                    {"D9": 2},
                )
                x, y = pin(placed, "MCU", "GPIO23")
                self.assertEqual(pin(placed, "R9", "1"), (x + GAP, y))
                rx, ry = pin(placed, "R9", "2")
                self.assertEqual(pin(placed, "D9", "A"), (rx + GAP, ry))

    def test_oled_capacitors_share_straight_power_rails(self):
        for side, other in (("left", "right"), ("right", "left")):
            with self.subTest(side=side):
                schematic = parse_schematic(
                    f"""
OLED: display
  {side}: VCC, GND
  {other}: SDA, SCL
C1: capacitor 470uF
C2: capacitor 100nF
MCU: controller
  right: 3V3, GND
MCU.3V3 -> OLED.VCC, C1.1, C2.1 : 3V3
MCU.GND -> OLED.GND, C1.2, C2.2 : GND
"""
                )
                cfg = LayoutConfig()
                nl = build_netlist(schematic, cfg.weights, symbols={"3V3", "GND"})
                shapes = {
                    c: PartModel(part, nl.symbols_of(c)).shape(0)
                    for c, part in schematic.components.items()
                }
                positions = {"MCU": (40, 40), "OLED": (40, 40), "C1": (0, 0), "C2": (100, 0)}
                placed = _Placed(positions, shapes, 0.0)
                self.assertTrue(place_oled(schematic, nl, placed))
                compact(placed, nl, COMPACT_GROUPS, rigid=OLED_GROUP)
                router = strict_route(schematic, nl, placed, cfg)
                emit(schematic, nl, placed, router, cfg)
                validate(schematic, placed)
                self.assertCountEqual(
                    [(t.component_id, t.net_name) for t in schematic.net_tags],
                    [(c, net) for c in ("MCU", "C1") for net in ("3V3", "GND")],
                )
                self.assertFalse(schematic.labels)

                def point(c, pin_id):
                    return schematic.components[c].pins[pin_id].position.as_tuple()

                for name, pin_id, leg in (("3V3", "VCC", "1"), ("GND", "GND", "2")):
                    start = point("OLED", pin_id)
                    near, far = point("C2", leg), point("C1", leg)
                    self.assertEqual(near[1], far[1])
                    self.assertLess(abs(near[0] - start[0]), abs(far[0] - start[0]))
                    tap, end = (near[0], start[1]), (far[0], start[1])
                    wires = {
                        frozenset((w.start.as_tuple(), w.end.as_tuple()))
                        for w in schematic.wires if w.net_name == name
                    }
                    expected = [(start, tap), (tap, end), (tap, near), (end, far)]
                    self.assertEqual(wires, {frozenset(segment) for segment in expected})
                    junctions = [j.point.as_tuple() for j in schematic.junctions if j.net_name == name]
                    self.assertCountEqual(junctions, [tap, end])
                    tag = next(t for t in schematic.net_tags if t.component_id == "C1" and t.net_name == name)
                    self.assertEqual(tag.terminal.as_tuple(), end)
                    self.assertEqual(tag.stub_end.y, start[1])
                    self.assertGreater((tag.stub_end.x - end[0]) * (end[0] - start[0]), 0)

    def test_capacitors_follow_tagged_power_pins(self):
        for side in ("left", "right"):
            with self.subTest(side=side):
                other = "right" if side == "left" else "left"
                placed = place(
                    f"""
OLED: DFRobot DFR0648 128x32 I2C
  {side}: VCC, GND
  {other}: SDA, SCL
C1: capacitor 470uF
C2: capacitor 100nF
OLED.VCC -> C1.1, C2.1 : 3V3
OLED.GND -> C1.2, C2.2 : GND
""",
                    {"OLED": (40, 40), "C1": (0, 0), "C2": (100, 0)},
                    {"C1": 1, "C2": 1},
                )
                for cap in ("C1", "C2"):
                    x, y = pin(placed, cap, "1")
                    vx, vy = pin(placed, "OLED", "VCC")
                    sx, _ = pin(placed, "OLED", "SDA")
                    self.assertLess(abs(x - vx), abs(x - sx))
                    self.assertLessEqual(abs(x - vx) + abs(y - vy), 14)
                a = footprint(placed, "C1")
                b = footprint(placed, "C2")
                self.assertGreaterEqual(max(b[0] - a[2], a[0] - b[2], b[1] - a[3], a[1] - b[3]), GAP)
