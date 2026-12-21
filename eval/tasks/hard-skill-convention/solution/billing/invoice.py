"""Invoices: lines, subtotal, VAT and a printable form."""

from dataclasses import dataclass, field

from .money import MoneyError, format_cents, percent_of

VAT_PERCENT = 20


@dataclass
class Line:
    sku: str
    description: str
    unit_cents: int
    qty: int = 1

    @property
    def total(self):
        return self.unit_cents * self.qty


@dataclass
class Invoice:
    lines: list = field(default_factory=list)

    def add(self, sku, description, unit_cents, qty=1):
        if not isinstance(unit_cents, int) or unit_cents < 0:
            raise MoneyError(f"bad unit price for {sku}: {unit_cents!r}")
        if not isinstance(qty, int) or qty < 1:
            raise MoneyError(f"bad quantity for {sku}: {qty!r}")
        self.lines.append(Line(sku, description, unit_cents, qty))
        return self.lines[-1]

    def apply_discount(self, percent):
        """One `DISC-<percent>` line worth `percent` % of each other line, rounded per line."""
        if not isinstance(percent, int) or isinstance(percent, bool) or not 1 <= percent <= 100:
            raise MoneyError(f"bad discount percent: {percent!r}")
        self.lines = [line for line in self.lines if not line.sku.startswith("DISC-")]
        off = sum(percent_of(line.total, percent) for line in self.lines)
        self.lines.append(Line(f"DISC-{percent}", f"Discount {percent}%", -off, 1))
        return self.lines[-1]

    def subtotal(self):
        return sum(line.total for line in self.lines)

    def vat(self):
        return percent_of(self.subtotal(), VAT_PERCENT)

    def total(self):
        return self.subtotal() + self.vat()

    def render(self):
        rows = [f"{line.qty} x {line.description} ({line.sku}) {format_cents(line.total)}" for line in self.lines]
        rows += [f"Subtotal {format_cents(self.subtotal())}",
                 f"VAT {VAT_PERCENT}% {format_cents(self.vat())}",
                 f"Total {format_cents(self.total())}"]
        return "\n".join(rows)
