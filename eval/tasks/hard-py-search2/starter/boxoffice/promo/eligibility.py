from ..catalog import category_of


def is_eligible(code, line):
    return category_of(line.sku) in code.categories
