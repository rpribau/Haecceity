#ifndef LEDGER_PAYEE_H
#define LEDGER_PAYEE_H

#define PAYEE_LEN 64

/* Canonical payee name for grouping: trims, collapses inner whitespace and drops a trailing
   legal suffix (", Inc.", " Inc", " Ltd", " LLC", " GmbH"). Case is kept. */
void payee_canonical(const char *in, char out[PAYEE_LEN]);

#endif
