import string


class SeatPlan:
    """Rows A, B, ... from the stage; seats numbered from 1. Taken seats are kept in a set."""

    def __init__(self, rows, seats_per_row):
        self.rows = list(string.ascii_uppercase[:rows])
        self.seats_per_row = seats_per_row
        self.taken = set()

    def is_free(self, row, seat):
        return (row, seat) not in self.taken

    def take(self, seats):
        for s in seats:
            if not self.is_free(*s):
                raise ValueError(f"seat {s[0]}{s[1]} is taken")
        self.taken.update(seats)

    def free_in_row(self, row):
        return [n for n in range(1, self.seats_per_row + 1) if self.is_free(row, n)]
