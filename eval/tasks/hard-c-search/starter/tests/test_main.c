#include "check.h"

int test_failures = 0;

int main(void) {
    test_money();
    test_date();
    test_csv();
    test_fmt();
    test_report();
    if (test_failures) {
        printf("%d check(s) failed\n", test_failures);
        return 1;
    }
    printf("all ledger tests passed\n");
    return 0;
}
