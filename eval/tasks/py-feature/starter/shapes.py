import math


class Circle:
    def __init__(self, radius):
        if radius < 0:
            raise ValueError("radius must be >= 0")
        self.radius = radius

    def area(self):
        return math.pi * self.radius**2

    def perimeter(self):
        return 2 * math.pi * self.radius


class Square:
    def __init__(self, side):
        if side < 0:
            raise ValueError("side must be >= 0")
        self.side = side

    def area(self):
        return self.side**2

    def perimeter(self):
        return 4 * self.side
