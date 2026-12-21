import csv
import io
import os
import unittest

from tally import config
from tally.cli import build_parser
from tally.exporters import get_exporter
from tests.helpers import RECORDS, records_file, run_cli

EXPECTED = (
    "id,name,team,score,active\n"
    "1,Ada,core,9,true\n"
    "2,\"Lin, Grace\",web,7.5,false\n"
    "3,\"Bo \"\"B\"\" Ek\",core,,\n"
)


class CsvExportTest(unittest.TestCase):
    def test_csv_is_an_allowed_format(self):
        self.assertIn("csv", config.allowed_formats())
        self.assertEqual(set(config.allowed_formats()), {"json", "tsv", "csv"})
        self.assertEqual(config.default_format(), "tsv")

    def test_exporter(self):
        out = get_exporter("csv")(RECORDS, ["id", "name", "team", "score", "active"])
        self.assertEqual(out, EXPECTED)

    def test_round_trips_through_csv_module(self):
        out = get_exporter("csv")(RECORDS, ["id", "name", "team", "score", "active"])
        rows = list(csv.reader(io.StringIO(out)))
        self.assertEqual(rows[2][1], "Lin, Grace")
        self.assertEqual(rows[3][1], "Bo \"B\" Ek")

    def test_cli(self):
        path = records_file()
        try:
            self.assertEqual(run_cli(["export", "--format", "csv", path]), EXPECTED)
        finally:
            os.remove(path)

    def test_help_mentions_csv(self):
        buf = io.StringIO()
        with self.assertRaises(SystemExit):
            import contextlib

            with contextlib.redirect_stdout(buf):
                build_parser().parse_args(["export", "--help"])
        self.assertIn("csv", buf.getvalue().split("formats:")[1])


if __name__ == "__main__":
    unittest.main()
