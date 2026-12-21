def luhn_digit(digits):
    total = 0
    for i, d in enumerate(reversed(digits)):
        n = int(d)
        if i % 2 == 0:
            n *= 2
            if n > 9:
                n -= 9
        total += n
    return (10 - total % 10) % 10


def make_barcode(order_no, seat_no):
    body = f"{order_no:07d}{seat_no:03d}"
    return body + str(luhn_digit(body))


def valid_barcode(code):
    return len(code) == 11 and code.isdigit() and luhn_digit(code[:-1]) == int(code[-1])
