---
name: billing-conventions
description: Use when changing anything in billing/ (prices, discounts, VAT, invoice lines). States this project's rules for money and discounts.
---
Rules for `billing/` in this project:

- Money is always an `int` number of cents. Never use floats or `Decimal`.
- Percentages go through `money.percent_of(cents, percent)` (rounds half up); never round yourself.
- A discount is never applied to the subtotal. It is one extra invoice line: sku `DISC-<percent>`, description
  `Discount <percent>%`, qty 1, and `unit_cents` equal to minus the sum of `percent_of(line.total, percent)` over the
  invoice's other lines (rounded per line, then summed). Append the `Line` directly: `Invoice.add` refuses negative
  prices on purpose.
- An invoice has at most one discount line: applying a new discount replaces the old one.
- `percent` must be an `int` from 1 to 100; anything else raises `MoneyError`.
- VAT is computed on the subtotal after the discount line (`Invoice.vat` already does this).
