import unittest

from relay.config import load
from relay.delivery import backoff


class DevTest(unittest.TestCase):
    def test_the_wait_of_dev_is_capped(self):
        self.assertEqual(backoff.wait(10, load("dev")), 15)
