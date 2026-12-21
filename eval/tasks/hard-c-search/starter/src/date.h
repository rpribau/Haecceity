#ifndef LEDGER_DATE_H
#define LEDGER_DATE_H

#include <stdbool.h>

struct date {
    int year;
    int month;
    int day;
};

/* Parses an ISO date "YYYY-MM-DD" and validates the day against the month (leap years included). */
bool date_parse(const char *s, struct date *out);
bool date_is_leap(int year);
int date_days_in_month(int year, int month);
/* Negative, zero or positive like strcmp. */
int date_compare(const struct date *a, const struct date *b);

#endif
