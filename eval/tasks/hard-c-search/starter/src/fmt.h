#ifndef LEDGER_FMT_H
#define LEDGER_FMT_H

#include "money.h"

#define FMT_MONEY_LEN 32

/* Formats cents with thousands separators: 123456 -> "1,234.56", -5 -> "-0.05". */
void fmt_money(cents_t amount, char out[FMT_MONEY_LEN]);

#endif
