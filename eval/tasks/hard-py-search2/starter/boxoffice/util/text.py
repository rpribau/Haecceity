import re


def slug(text):
    return re.sub(r"[^a-z0-9]+", "-", text.lower()).strip("-")


def initials(name):
    return "".join(part[0].upper() for part in name.split() if part)
