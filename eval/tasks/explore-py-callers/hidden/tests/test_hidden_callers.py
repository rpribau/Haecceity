"""Hidden check for explore-py-callers: copied in by the eval runner only after the agent has finished."""

import unittest
from pathlib import Path

CALLERS = {
    "fleet/billing/invoice.py:line_total",
    "fleet/billing/refunds.py:refund_amount",
    "fleet/dispatch/engine.py:price_leg",
    "fleet/dispatch/quote.py:quick_quote",
    "fleet/partners/adapter.py:PartnerAdapter.estimate",
    "fleet/reports/monthly.py:_row",
}


class HiddenCallersTest(unittest.TestCase):
    def test_the_list_is_exact(self):
        lines = Path("callers.txt").read_text().splitlines()
        self.assertEqual({line.strip() for line in lines if line.strip()}, CALLERS)
