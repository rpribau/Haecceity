#include "loader.h"

#include <stdio.h>
#include <string.h>

static int failures = 0;

#define CHECK(cond)                                                    \
    do {                                                               \
        if (!(cond)) {                                                 \
            printf("FAIL %s:%d: %s\n", __FILE__, __LINE__, #cond);     \
            failures++;                                                \
        }                                                              \
    } while (0)

static void test_basic(void) {
    struct kv_store store;
    struct parse_error err = {0, NULL};
    const char *text = "# service config\nname = api\n\n  port=8080  \nmode = fast # not a comment\n";
    CHECK(load_config(text, &store, &err) == 0);
    CHECK(store.count == 3);
    CHECK(strcmp(kv_get(&store, "name"), "api") == 0);
    CHECK(strcmp(kv_get(&store, "port"), "8080") == 0);
    CHECK(strcmp(kv_get(&store, "mode"), "fast # not a comment") == 0);
    CHECK(kv_get(&store, "missing") == NULL);
}

static void test_override(void) {
    struct kv_store store;
    struct parse_error err = {0, NULL};
    CHECK(load_config("a = 1\nb = 2\na = 3", &store, &err) == 0);
    CHECK(store.count == 2);
    CHECK(strcmp(kv_get(&store, "a"), "3") == 0);
}

static void test_errors(void) {
    struct kv_store store;
    struct parse_error err = {0, NULL};
    CHECK(load_config("a = 1\nnot a pair\n", &store, &err) == -1);
    CHECK(err.line == 2);
    CHECK(err.msg != NULL && strcmp(err.msg, "expected key = value") == 0);
    CHECK(load_config("ok = 1\n\n = 2\n", &store, &err) == -1);
    CHECK(err.line == 3);
    CHECK(strcmp(err.msg, "empty key") == 0);
}

static void test_parse_line(void) {
    struct kv_store store;
    struct parse_error err = {0, NULL};
    kv_init(&store);
    CHECK(parse_line("  # only a comment", &store, &err));
    CHECK(parse_line("x=y", &store, &err));
    CHECK(!parse_line("=y", &store, &err));
    CHECK(store.count == 1);
}

int main(void) {
    test_basic();
    test_override();
    test_errors();
    test_parse_line();
    if (failures) {
        printf("%d check(s) failed\n", failures);
        return 1;
    }
    printf("all config tests passed\n");
    return 0;
}
