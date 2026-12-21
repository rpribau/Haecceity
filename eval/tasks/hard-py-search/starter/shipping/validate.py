from .errors import InvalidParcel

MAX_WEIGHT_KG = 30
MAX_SIDE_CM = 150
MAX_GIRTH_CM = 300


def validate_parcel(parcel):
    sides = sorted((parcel.length_cm, parcel.width_cm, parcel.height_cm))
    if min(sides) <= 0 or parcel.weight_kg <= 0:
        raise InvalidParcel("sizes and weight must be positive")
    if parcel.weight_kg > MAX_WEIGHT_KG:
        raise InvalidParcel(f"over {MAX_WEIGHT_KG} kg")
    if sides[2] > MAX_SIDE_CM:
        raise InvalidParcel(f"longest side over {MAX_SIDE_CM} cm")
    if sides[2] + 2 * (sides[0] + sides[1]) > MAX_GIRTH_CM:
        raise InvalidParcel(f"length plus girth over {MAX_GIRTH_CM} cm")
