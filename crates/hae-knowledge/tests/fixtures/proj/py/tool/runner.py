import os
from .helpers import tidy


class Runner:
    def go(self):
        tidy()
        return prepare()


def prepare():
    return os.getcwd()
