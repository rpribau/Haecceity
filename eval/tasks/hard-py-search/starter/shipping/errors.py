class ShippingError(ValueError):
    """Base class for shipping problems the customer can fix."""


class InvalidAddress(ShippingError):
    pass


class InvalidParcel(ShippingError):
    pass


class NoService(ShippingError):
    """No carrier serves this route with this parcel."""
