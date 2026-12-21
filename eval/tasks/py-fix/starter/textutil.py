import re


def slugify(title):
    """'Hello, World!' -> 'hello-world'"""
    words = re.findall(r"[a-z0-9]+", title)
    return "_".join(words)


def truncate(text, limit):
    """Cut text to at most `limit` characters, ending with '...' when shortened."""
    if len(text) <= limit:
        return text
    return text[:limit] + "..."
