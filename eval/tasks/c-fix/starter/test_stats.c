#include <stdio.h>
#include "stats.h"

static int failures = 0;

#define CHECK(cond) do { if (!(cond)) { printf("FAIL: %s (line %d)\n", #cond, __LINE__); failures++; } } while (0)

int main(void) {
    int a[] = {3, 1, 2};
    int b[] = {1, 5, 9};
    int c[] = {1, 2};
    int d[] = {-4, -2, -7};
    CHECK(max_of(a, 3) == 3);
    CHECK(max_of(b, 3) == 9);
    CHECK(max_of(d, 3) == -2);
    CHECK(mean_of(c, 2) == 1.5);
    CHECK(mean_of(b, 3) == 5.0);
    if (failures == 0) printf("all tests passed\n");
    return failures != 0;
}
