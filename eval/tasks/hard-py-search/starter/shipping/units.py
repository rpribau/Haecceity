KG_PER_LB = 0.45359237
CM_PER_IN = 2.54


def lb_to_kg(lb):
    return lb * KG_PER_LB


def kg_to_lb(kg):
    return kg / KG_PER_LB


def in_to_cm(inches):
    return inches * CM_PER_IN


def cm_to_in(cm):
    return cm / CM_PER_IN
