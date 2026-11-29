import unittest

from group_labels import fallback_titles


class FallbackTitleTest(unittest.TestCase):
    def test_uses_repeated_body_phrases_and_downranks_the_atlas_vocabulary(self):
        rows = [
            {"title": "mardi", "body_excerpt": body}
            for body in ["Journal. Allocation de palettes."] * 5
            + ["Journal. Analyse de fréquentation."] * 10
        ]
        self.assertEqual(fallback_titles(rows, [range(5)]), ["Allocation de palettes"])

    def test_repeating_in_only_one_body_is_not_evidence(self):
        rows = [
            {"title": "Notifications", "body_excerpt": "notification " * 100},
            *[{"title": "Notifications", "body_excerpt": "aujourd'hui"}] * 4,
        ]
        self.assertEqual(fallback_titles(rows, [range(5)]), [None])

    def test_simple_plurals_share_one_vote(self):
        rows = [
            {"title": "", "body_excerpt": "Notifications. cahier."},
            {"title": "", "body_excerpt": "notification. carnet."},
            *[{"title": "", "body_excerpt": "cahier. carnet."}] * 4,
        ]
        self.assertEqual(fallback_titles(rows, [range(2)]), ["Notifications"])
