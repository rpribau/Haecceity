#include <string.h>

#include "check.h"
#include "fmt.h"

void test_fmt(void) {
    char out[FMT_MONEY_LEN];
    fmt_money(123456, out);
    CHECK(strcmp(out, "1,234.56") == 0);
    fmt_money(-5, out);
    CHECK(strcmp(out, "-0.05") == 0);
    fmt_money(100000000, out);
    CHECK(strcmp(out, "1,000,000.00") == 0);
    fmt_money(0, out);
    CHECK(strcmp(out, "0.00") == 0);
}
