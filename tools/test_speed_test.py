import unittest

import speed_test

HELP = """Global options:
  --frames <N>
          Run N frames

Machine options (run `rcd <machine> --help` for just one;
machines listed together take the same options):

amiga-1200
  --rom <file path>
          Kickstart
atari-130xe, atari-65xe,
atari-800xl
  --execution-mode <execution-mode>
zx81
  --rom <file path>
"""


class SpeedTest(unittest.TestCase):
    def test_every_machine_the_help_lists_is_found(self):
        self.assertEqual(
            speed_test.machine_ids(HELP),
            ["amiga-1200", "atari-130xe", "atari-65xe", "atari-800xl", "zx81"],
        )

    def test_which_machines_have_two_speeds(self):
        self.assertEqual(
            speed_test.with_execution_mode(HELP),
            {"atari-130xe", "atari-65xe", "atari-800xl"},
        )

    def test_frames_a_second_from_the_report(self):
        said = "firmware: rom <- x\nran 600 frames, 480780 cycles, 4.000s elapsed\n"
        self.assertEqual(speed_test.frames_per_second(said), 150.0)
        self.assertIsNone(speed_test.frames_per_second("error: no firmware"))


if __name__ == "__main__":
    unittest.main()
