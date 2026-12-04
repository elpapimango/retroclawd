import unittest

import make_probe_adf as m


class BootBlock(unittest.TestCase):
    def test_checksum_makes_the_block_sum_to_all_ones(self):
        block = m.boot_block(bytes(range(12)))
        self.assertEqual(len(block), 1024)
        self.assertEqual(block[:4], b"DOS\0")
        self.assertTrue(m.checksum_ok(block))

    def test_code_sits_at_offset_12(self):
        self.assertEqual(m.boot_block(b"\x4e\x71")[12:14], b"\x4e\x71")

    def test_too_much_code_is_refused(self):
        with self.assertRaises(ValueError):
            m.boot_block(bytes(1013))

    def test_adf_is_880_kib(self):
        self.assertEqual(len(m.make_adf(b"\x60\xfe")), 901120)


if __name__ == "__main__":
    unittest.main()
