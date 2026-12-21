class BoxOfficeError(ValueError):
    """Base class for problems the customer can fix."""


class UnknownProduct(BoxOfficeError):
    pass


class UnknownCode(BoxOfficeError):
    pass


class InvalidBasket(BoxOfficeError):
    pass


class SoldOut(BoxOfficeError):
    pass
