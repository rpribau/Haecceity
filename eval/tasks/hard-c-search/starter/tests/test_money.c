#include "check.h"
#include "money.h"

void test_money(void) {
    cents_t c = 0;
    CHECK(money_parse("12", &c) && c == 1200);
    CHECK(money_parse("12.5", &c) && c == 1250);
    CHECK(money_parse("1,234.05", &c) && c == 123405);
    CHECK(money_parse("-3.10", &c) && c == -310);
    CHECK(money_parse("(3.10)", &c) && c == -310);
    CHECK(!money_parse("3.105", &c));
    CHECK(!money_parse("abc", &c));
    CHECK(!money_parse("", &c));
    CHECK_CENTS(money_round(12.5), 13);
    CHECK_CENTS(money_round(-12.5), -13);
    CHECK_CENTS(money_percent(1999, 7.5), 150);
}
