def is_valid_for(code, region, on):
    """Whether a code can be used in a shop for a performance on the given date."""
    return region in code.shops and code.starts <= on <= code.ends
