from shapes import Circle, Square

SHAPES = {
    "circle": Circle,
    "square": Square,
}


def make(name, *args):
    try:
        cls = SHAPES[name]
    except KeyError:
        raise ValueError(f"unknown shape: {name}") from None
    return cls(*args)
