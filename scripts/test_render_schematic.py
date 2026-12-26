import unittest

from schematic_txt.layout.config import LayoutConfig
from schematic_txt.layout.engine import _Placed
from schematic_txt.layout.netlist import build_netlist
from schematic_txt.layout.placement import PartModel
from schematic_txt.parser import parse_schematic

from scripts.render_schematic import COMPACT_GROUPS, GAP, compact, footprint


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


    def test_oled_filter_group_compacts(self):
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
R10: resistor 15ohm
MCU: controller
  right: 3V3, GND
MCU.3V3 -> R10.2 : 3V3
R10.1 -> OLED.VCC, C1.1, C2.1 : OLED_3V3
MCU.GND -> OLED.GND, C1.2, C2.2 : GND
""",
                    {"MCU": (40, 40), "OLED": (40, 40), "C1": (0, 0), "C2": (100, 0), "R10": (0, 80)},
                    {"C1": 1, "C2": 1},
                )
                for cap in ("C1", "C2"):
                    x, y = pin(placed, cap, "1")
                    vx, vy = pin(placed, "OLED", "VCC")
                    sx, _ = pin(placed, "OLED", "SDA")
                    self.assertLess(abs(x - vx), abs(x - sx))
                    self.assertLessEqual(abs(x - vx) + abs(y - vy), 14)
                rx, ry = pin(placed, "R10", "1")
                cap_distance = min(
                    abs(rx - x) + abs(ry - y)
                    for x, y in (pin(placed, cap, "1") for cap in ("C1", "C2"))
                )
                self.assertLessEqual(cap_distance, 14)
                a = footprint(placed, "C1")
                b = footprint(placed, "C2")
                self.assertGreaterEqual(max(b[0] - a[2], a[0] - b[2], b[1] - a[3], a[1] - b[3]), GAP)
