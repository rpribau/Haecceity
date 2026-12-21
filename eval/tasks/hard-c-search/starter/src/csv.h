#ifndef LEDGER_CSV_H
#define LEDGER_CSV_H

#define CSV_MAX_FIELDS 8
#define CSV_FIELD_LEN 64

/* Splits one CSV line (RFC 4180 quoting: "a, b" and "say ""hi""") into fields.
   Returns the number of fields written. Over-long fields are truncated. */
int csv_split(const char *line, char fields[][CSV_FIELD_LEN], int max_fields);

#endif
