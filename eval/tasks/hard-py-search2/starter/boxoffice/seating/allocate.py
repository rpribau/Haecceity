from ..errors import SoldOut


def best_block(plan, n):
    """n adjacent free seats, as close to the stage and to the middle of the row as possible."""
    middle = (plan.seats_per_row + 1) / 2
    best = None
    for row_index, row in enumerate(plan.rows):
        for first in range(1, plan.seats_per_row - n + 2):
            block = [(row, s) for s in range(first, first + n)]
            if all(plan.is_free(*seat) for seat in block):
                score = (row_index, abs(first + (n - 1) / 2 - middle))
                if best is None or score < best[0]:
                    best = (score, block)
    if best is None:
        raise SoldOut(f"no block of {n} seats left")
    return best[1]
