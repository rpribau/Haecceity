from shapes import Circle, Rectangle, Square

SHAPES = {
    "circle": Circle,
    "square": Square,
    "rectangle": Rectangle,
}


def make(name, *args):
    try:
        cls = SHAPES[name]
    except KeyError:
        raise ValueError(f"unknown shape: {name}") from None
    return cls(*args)
