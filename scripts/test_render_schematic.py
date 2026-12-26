import unittest

from schematic_txt.layout.config import LayoutConfig
from schematic_txt.layout.engine import _Placed
from schematic_txt.layout.netlist import build_netlist
from schematic_txt.layout.placement import PartModel
from schematic_txt.parser import parse_schematic

from scripts.render_schematic import COMPACT_GROUPS, GAP, compact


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
