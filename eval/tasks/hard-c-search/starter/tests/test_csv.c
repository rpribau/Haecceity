#include <string.h>

#include "check.h"
#include "csv.h"

void test_csv(void) {
    char f[CSV_MAX_FIELDS][CSV_FIELD_LEN];
    CHECK(csv_split("a,b,c", f, CSV_MAX_FIELDS) == 3);
    CHECK(strcmp(f[0], "a") == 0 && strcmp(f[2], "c") == 0);
    CHECK(csv_split("x,,z", f, CSV_MAX_FIELDS) == 3 && f[1][0] == '\0');
    CHECK(csv_split("2026-03-02,\"Smith, Jones\",legal,400.00", f, CSV_MAX_FIELDS) == 4);
    CHECK(strcmp(f[1], "Smith, Jones") == 0);
    CHECK(strcmp(f[3], "400.00") == 0);
    CHECK(csv_split("\"only\"", f, CSV_MAX_FIELDS) == 1 && strcmp(f[0], "only") == 0);
    CHECK(csv_split("a,b,c,d", f, 2) == 2);
}
