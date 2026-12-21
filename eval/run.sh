#!/bin/sh
# See run.py for options: eval/run.sh --help
exec python3 "$(dirname "$0")/run.py" "$@"
