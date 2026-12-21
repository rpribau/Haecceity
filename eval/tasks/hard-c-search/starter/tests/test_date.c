#include "check.h"
#include "date.h"

void test_date(void) {
    struct date d, e;
    CHECK(date_parse("2024-02-29", &d) && d.year == 2024 && d.month == 2 && d.day == 29);
    CHECK(!date_parse("2023-02-29", &d));
    CHECK(!date_parse("2023-13-01", &d));
    CHECK(!date_parse("2023-1-01", &d));
    CHECK(date_is_leap(2000) && !date_is_leap(1900));
    CHECK(date_parse("2026-03-01", &d) && date_parse("2026-02-28", &e) && date_compare(&d, &e) > 0);
}
