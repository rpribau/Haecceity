#include <stdlib.h>
#include <string.h>

#include "check.h"
#include "payee_report.h"
#include "report.h"

static const char *LEDGER =
    "date,payee,category,amount\n"
    "2026-02-27,Northwind Rail,rail,88.20\n"
    "2026-03-02,\"ACME, Inc.\",Office Supplies,240.00\n"
    "2026-03-03,Blue Door Bistro,meals,42.75\n"
    "2026-03-05,City Taxi,taxi,19.40\n"
    "2026-03-09,\"The \"\"Corner\"\" Cafe\",food,12.50\n"
    "2026-03-11,ACME Inc,office,(15.00)\n"
    "2026-03-12,\"Smith, Jones\",legal,400.00\n"
    "2026-03-17,Blue Door Bistro,Restaurants,31.20\n"
    "2026-03-20,Northwind Rail,rail,1,240.00\n"
    "2026-03-20,\"Northwind Rail\",rail,\"1,240.00\"\n"
    "2026-03-24,Paper & Co,stationery,18.99\n"
    "2026-03-30,,,5.00\n"
    "2026-04-01,City Taxi,travel,22.10\n";

void test_report(void) {
    static struct ledger l;
    struct report r;
    ledger_load(&l, LEDGER);
    report_month(&l, 2026, 3, &r);

    CHECK_CENTS(report_category_total(&r, "meals"), 8645);
    CHECK_CENTS(report_category_total(&r, "office"), 24399);
    CHECK_CENTS(report_category_total(&r, "travel"), 125940);
    CHECK_CENTS(report_category_total(&r, "legal"), 40000);
    CHECK_CENTS(report_category_total(&r, "uncategorized"), 500);
    CHECK_CENTS(report_category_total(&r, "rail"), 0);
    CHECK_CENTS(r.grand_total, 199484);

    char *text = report_render(&r);
    const char *expected =
        "Report 2026-03\n"
        "legal              1       400.00\n"
        "meals              3        86.45\n"
        "office             3       243.99\n"
        "travel             2     1,259.40\n"
        "uncategorized      1         5.00\n"
        "TOTAL                    1,994.84\n";
    if (strcmp(text, expected) != 0) {
        printf("FAIL %s:%d: report text differs\n--- expected\n%s--- got\n%s", __FILE__, __LINE__, expected, text);
        test_failures++;
    }
    free(text);

    char payee[PAYEE_LEN];
    cents_t total = 0;
    CHECK(payee_top_spender(&l, payee, &total) >= 0);
    CHECK(strcmp(payee, "Northwind Rail") == 0);
    CHECK_CENTS(total, 132820);
}
