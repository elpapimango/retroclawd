import unittest

import speed_test

LIST = """available machines:
home computers:
- amiga-1200
- atari-130xe
- atari-65xe
console:
- sega-genesis (genesis, megadrive, md)
- zx81
"""


class SpeedTest(unittest.TestCase):
    def test_every_machine_the_list_names_is_found(self):
        self.assertEqual(
            speed_test.machine_ids(LIST),
            ["amiga-1200", "atari-130xe", "atari-65xe", "sega-genesis", "zx81"],
        )

    def test_a_machine_with_two_speeds_lists_the_option_in_its_help(self):
        self.assertTrue(speed_test.has_execution_mode("  --execution-mode <execution-mode>\n          fast or accurate"))
        self.assertFalse(speed_test.has_execution_mode("  --rom <file path>\n"))

    def test_frames_a_second_from_the_report(self):
        said = "firmware: rom <- x\nran 600 frames, 480780 cycles, 4.000s elapsed\n"
        self.assertEqual(speed_test.frames_per_second(said), 150.0)
        self.assertIsNone(speed_test.frames_per_second("error: no firmware"))


if __name__ == "__main__":
    unittest.main()
