# Upper bounds (inclusive, kg) of the weight bands on the rate card.
BANDS = (1.0, 2.0, 5.0, 10.0, 20.0, 30.0)


def band_index(kg):
    for i, upper in enumerate(BANDS):
        if kg <= upper:
            return i
    raise ValueError(f"{kg} kg is over the heaviest band")
