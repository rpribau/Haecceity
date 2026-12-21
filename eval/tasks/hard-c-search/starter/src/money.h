#ifndef LEDGER_MONEY_H
#define LEDGER_MONEY_H

#include <stdbool.h>

/* Amounts are whole cents. */
typedef long cents_t;

/* Parses "12", "12.5", "12.50", "-3.10", "1,234.00" or the accounting form "(3.10)" for a negative.
   Returns false on anything else, including more than two decimals. */
bool money_parse(const char *s, cents_t *out);

/* Rounds a fractional cent amount half away from zero. */
cents_t money_round(double cents);

/* Applies a percentage (e.g. 7.5 for 7.5 %) to an amount, rounded to the cent. */
cents_t money_percent(cents_t amount, double percent);

#endif
