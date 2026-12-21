"""Offline tests of eval/provider_check.py: `python3 -m unittest discover -s eval/tests`."""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import provider_check as pc  # noqa: E402

# The NVIDIA gateway's real overflow body (Laguna, EV3 2026-12-08), message only.
BODY = ("This model's maximum context length is 262144 tokens. However, your messages resulted in 338822 tokens. "
        "Please reduce the length of the messages.")


class ProviderCheckTest(unittest.TestCase):
    def test_the_real_overflow_body_is_detected_and_its_window_read(self):
        self.assertTrue(pc.is_context_overflow(BODY))
        self.assertEqual(pc.overflow_limit(BODY), 262144)
        self.assertEqual(pc.overflow_limit("prompt is too long: 210000 tokens > 200000 maximum"), 200000)
        self.assertIsNone(pc.overflow_limit("maximum context length is 12 tokens"))

    def test_the_plan_per_model(self):
        names = lambda m: [f"{c}:{l}" for c, l, _ in pc.plan(m, pc.CHECKS)]  # noqa: E731
        self.assertEqual(len(names("minimaxai/minimax-m3.1-flash")), 10, "the toggle model gets two more")
        self.assertEqual(len(names("z-ai/glm-5.3-flash")), 8)
        self.assertEqual(names("z-ai/glm-5.3-flash")[:2], ["round:A", "round:D"])

    def test_round_d_needs_the_calls_of_a(self):
        steps = pc.plan("poolside/laguna-xs-2.1", ["round"])
        self.assertIsNone(steps[1][2]({}))
        a = {"calls": [{"id": "c1", "name": "read", "arguments": '{"filePath": "a.txt"}'}]}
        body = steps[1][2]({"round:A": a})
        self.assertEqual([m["role"] for m in body["messages"]], ["system", "user", "assistant", "tool"])

    def test_the_over_window_prompt_is_over_the_window(self):
        # 1.5x by the 4-characters estimate; the filler tokenizes at about 0.86 per estimated token.
        _, _, make = pc.plan("poolside/laguna-xs-2.1", ["long"])[1]
        chars = len(make({})["messages"][0]["content"])
        self.assertGreater(chars / 4 * 0.86, 262144)

    def test_scrub_drops_ids_and_key_words(self):
        key, auth = "nv" + "api-", "Bear" + "er"   # split so a key scan of the repository does not match the test
        self.assertEqual(pc.scrub(f"id 123e4567-e89b-12d3-a456-426614174000 {key}x {auth}"), "id <id> <key>x <auth>")


if __name__ == "__main__":
    unittest.main()
