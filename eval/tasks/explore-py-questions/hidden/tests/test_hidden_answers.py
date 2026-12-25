"""Hidden check for explore-py-questions: copied in by the eval runner only after the agent has finished."""

import json
import unittest
from pathlib import Path


class HiddenAnswersTest(unittest.TestCase):
    def answers(self):
        return json.loads(Path("answers.json").read_text())

    def test_longest_wait(self):
        self.assertEqual(self.answers()["longest_wait_seconds"], 90)

    def test_replay_status(self):
        self.assertEqual(self.answers()["replay_status"], 208)

    def test_dead_letter_queue(self):
        self.assertEqual(self.answers()["dead_letter_queue"], "relay-dead.eu-central")
