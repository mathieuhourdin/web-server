import re
import unittest

import numpy as np

import compute
import episodes


class WordTokenizer:
    """One token per word, with character offsets, like a fast tokenizer."""

    def __call__(self, text, **_):
        return {"offset_mapping": [m.span() for m in re.finditer(r"\S+", text)]}


class FakeModel:
    tokenizer = WordTokenizer()

    def encode(self, texts, **_):
        out = []
        for text in texts:
            rng = np.random.default_rng(abs(hash(text)) % 2**32)
            v = rng.normal(size=1024)
            out.append(v / np.linalg.norm(v))
        return np.asarray(out, dtype=np.float32)


class PassageTest(unittest.TestCase):
    def setUp(self):
        self.chunk_tokens = compute.CHUNK_TOKENS
        compute.CHUNK_TOKENS = 5

    def tearDown(self):
        compute.CHUNK_TOKENS = self.chunk_tokens

    def test_ranges_point_into_the_content_and_the_vector_keeps_its_recipe(self):
        model = FakeModel()
        content = "  un deux trois quatre cinq six sept huit neuf dix onze douze"
        [result] = compute.embed_passages(model, [{"title": "Titre", "content": content}], 4, max_chunks=2)
        pieces = [content[p["start"]:p["end"]].strip() for p in result["passages"]]
        # The chunker cuts at the blank line after the title: a title-only first chunk.
        self.assertEqual(pieces, ["", "un deux trois quatre cinq", "six sept huit neuf dix", "onze douze"])
        expected = compute.embed(model, [f"Titre\n\n{content}".strip()], 4, max_chunks=2)[0]
        np.testing.assert_allclose(result["vector"], expected, rtol=1e-6)

    def test_a_shortened_trace_keeps_passages_of_the_full_text(self):
        model = FakeModel()
        full = " ".join(f"mot{i}" for i in range(40))
        short = full[:30]
        [result] = compute.embed_passages(model, [{"title": "", "content": short, "full_content": full}], 4)
        self.assertEqual(result["passages"][-1]["end"], len(full))
        expected = compute.embed(model, [f"\n\n{short}".strip()], 4, max_chunks=8)[0]
        np.testing.assert_allclose(result["vector"], expected, rtol=1e-6)


class EpisodeTest(unittest.TestCase):
    def test_two_subjects_far_apart_in_time_are_two_episodes_and_noise_is_none(self):
        rng = np.random.default_rng(0)
        a, b = rng.normal(size=1024), rng.normal(size=1024)
        rows = []
        for day in range(0, 120, 3):
            if day < 30:
                v = a + 0.5 * rng.normal(size=1024)
            elif 60 <= day < 90:
                v = b + 0.5 * rng.normal(size=1024)
            else:
                v = rng.normal(size=1024)
            rows.append({"trace_id": f"t{day}", "day": day, "title": "", "text": "mot",
                         "embedding": (v / np.linalg.norm(v)).tolist()})
        out = episodes.episodes(rows, {"time_scale_days": 28, "neighbours": 5, "resolution": 0.05,
                                       "min_entries": 3, "form_axes": [], "sealed_centroids": []})
        found = [sorted(rows[i]["day"] for i in e["members"]) for e in out["episodes"]]
        self.assertEqual(len(found), 2)
        self.assertTrue(all(d < 30 for d in found[0]) and all(60 <= d < 90 for d in found[1]))
        self.assertEqual(sorted(out["display_order"]), [0, 1])


if __name__ == "__main__":
    unittest.main()
