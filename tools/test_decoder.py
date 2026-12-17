import unittest

try:
    from extract_world import point, fields, msg
except Exception as error:  # extract_world resolves the game at import time
    point = fields = msg = None
    IMPORT_ERROR = error
else:
    IMPORT_ERROR = None


@unittest.skipUnless(
    IMPORT_ERROR is None,
    "extract_world needs an installed game world: %r" % (IMPORT_ERROR,),
)
class DecoderTests(unittest.TestCase):
    def test_parent_rotation_scale_translation(self):
        root = dict(id="r", parent="", trs=([10, 20, 30], [0, 0, 1, 0], [2, 3, 4]))
        child = dict(id="c", parent="r", trs=([1, 2, 3], [0, 0, 0, 1], [1, 1, 1]))
        self.assertEqual(point(child, [1, 0, 0], {"r": root, "c": child}), [6, 14, 42])

    def test_missing_parent_is_rejected(self):
        with self.assertRaisesRegex(ValueError, "missing parent"):
            point(
                dict(id="c", parent="absent", trs=([0] * 3, [0, 0, 0, 1], [1] * 3)),
                [0] * 3,
                {},
            )

    def test_length_is_checked(self):
        with self.assertRaises(ValueError):
            msg(b"\x05abc", 0)

    def test_repeated_fields_preserved(self):
        self.assertEqual(fields(b"\x10\x01\x10\x02")[2], [1, 2])


if __name__ == "__main__":
    unittest.main()
