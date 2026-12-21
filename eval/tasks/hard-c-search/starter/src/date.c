#include "date.h"

#include <ctype.h>
#include <string.h>

bool date_is_leap(int year) {
    return (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
}

int date_days_in_month(int year, int month) {
    static const int days[12] = {31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31};
    if (month < 1 || month > 12) {
        return 0;
    }
    return month == 2 && date_is_leap(year) ? 29 : days[month - 1];
}

static int digits(const char *s, int n) {
    int v = 0;
    for (int i = 0; i < n; i++) {
        if (!isdigit((unsigned char)s[i])) {
            return -1;
        }
        v = v * 10 + (s[i] - '0');
    }
    return v;
}

bool date_parse(const char *s, struct date *out) {
    if (strlen(s) != 10 || s[4] != '-' || s[7] != '-') {
        return false;
    }
    int y = digits(s, 4), m = digits(s + 5, 2), d = digits(s + 8, 2);
    if (y < 0 || m < 1 || m > 12 || d < 1 || d > date_days_in_month(y, m)) {
        return false;
    }
    out->year = y;
    out->month = m;
    out->day = d;
    return true;
}

int date_compare(const struct date *a, const struct date *b) {
    if (a->year != b->year) {
        return a->year - b->year;
    }
    if (a->month != b->month) {
        return a->month - b->month;
    }
    return a->day - b->day;
}
