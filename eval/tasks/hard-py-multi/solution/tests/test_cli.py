import contextlib
import io
import os
import unittest

from tally.cli import build_parser
from tests.helpers import records_file, run_cli


class CliTest(unittest.TestCase):
    def setUp(self):
        self.path = records_file()

    def tearDown(self):
        os.remove(self.path)

    def test_export_defaults_to_tsv(self):
        self.assertTrue(run_cli(["export", self.path]).startswith("id\tname\t"))

    def test_export_help_lists_formats(self):
        buf = io.StringIO()
        with contextlib.redirect_stdout(buf), self.assertRaises(SystemExit):
            build_parser().parse_args(["export", "--help"])
        text = buf.getvalue()
        self.assertIn("--format {json,tsv,csv}", text)
        self.assertIn("formats:\n  json   a JSON array, one object per record\n  tsv    tab-separated, one header line\n  csv    comma-separated, one header line\n", text)

    def test_top(self):
        self.assertEqual(run_cli(["top", "team", self.path]), "2\tcore\n1\tweb\n")


if __name__ == "__main__":
    unittest.main()
