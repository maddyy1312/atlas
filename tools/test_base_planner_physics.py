"""Small synthetic regressions for authored collider transforms and convex hulls."""

import unittest
import numpy as np
from base_planner_physics import convex_hull, transform_physics


class ColliderImportTests(unittest.TestCase):
    def test_convex_cube_ignores_inner_and_coplanar_points(self):
        points = [[x, y, z] for x in (-1, 1) for y in (-1, 1) for z in (-1, 1)]
        triangles = convex_hull(points + [[0, 0, 0], [1, 0, 0]])
        self.assertEqual(len(triangles), 12)
        # Every normal must point away from an interior point.
        for a, b, c in np.asarray(triangles):
            self.assertLess(np.dot(np.cross(b - a, c - a), -a), 0)

    def test_degenerate_hull_is_explicit(self):
        with self.assertRaises(ValueError):
            convex_hull([[0, 0, 0], [1, 0, 0], [0, 0, 1], [1, 0, 1]])

    def test_part_transform_preserves_input_and_qualifies_instance_ids(self):
        original = {
            "physical_colliders": [
                {"id": "wall", "center": [1, 0, 0], "axes": np.eye(3).tolist()}
            ]
        }
        transformed = transform_physics(original, [5, 0, 0], 90)["physical_colliders"][
            0
        ]
        np.testing.assert_allclose(transformed["center"], [5, 0, -1], atol=1e-6)
        self.assertNotEqual(transformed["id"], "wall")
        self.assertEqual(original["physical_colliders"][0]["center"], [1, 0, 0])


if __name__ == "__main__":
    unittest.main()
