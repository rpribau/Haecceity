import json
import unittest

from tally import config
from tally.exporters import EXPORTERS, export_json, export_tsv, get_exporter
from tests.helpers import RECORDS

COLUMNS = ["id", "name", "team", "score", "active"]


class ExportersTest(unittest.TestCase):
    def test_json(self):
        rows = json.loads(export_json(RECORDS, COLUMNS))
        self.assertEqual(rows[2]["active"], None)
        self.assertEqual(list(rows[0]), COLUMNS)

    def test_tsv(self):
        self.assertEqual(
            export_tsv(RECORDS, COLUMNS),
            "id\tname\tteam\tscore\tactive\n"
            "1\tAda\tcore\t9\ttrue\n"
            "2\tLin, Grace\tweb\t7.5\tfalse\n"
            "3\tBo \"B\" Ek\tcore\t\t\n",
        )

    def test_allowed_formats(self):
        self.assertEqual(config.allowed_formats(), ["json", "tsv", "csv"])
        self.assertEqual(config.default_format(), "tsv")

    def test_every_allowed_format_has_an_exporter(self):
        for name in config.allowed_formats():
            self.assertIs(get_exporter(name), EXPORTERS[name])

    def test_unknown_format(self):
        with self.assertRaises(KeyError):
            get_exporter("xml")


if __name__ == "__main__":
    unittest.main()
