#include <stdio.h>
#include <string.h>
#include "strutil.h"

static int failures = 0;

#define CHECK(cond) do { if (!(cond)) { printf("FAIL: %s (line %d)\n", #cond, __LINE__); failures++; } } while (0)

int main(void) {
    char buf[] = "abc1";
    str_upper(buf);
    CHECK(strcmp(buf, "ABC1") == 0);
    CHECK(count_words(NULL) == 0);
    CHECK(count_words("") == 0);
    CHECK(count_words("   ") == 0);
    CHECK(count_words("hello") == 1);
    CHECK(count_words("  hello   world ") == 2);
    CHECK(count_words("a\tb\nc d") == 4);
    if (failures == 0) printf("all tests passed\n");
    return failures != 0;
}
