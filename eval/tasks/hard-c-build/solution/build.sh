#!/bin/sh
# Builds the config library and its test runner.
set -e
cd "$(dirname "$0")"
cc -std=c11 -Wall -Werror -o test_config test_config.c kv.c loader.c parser.c
