#ifndef LEDGER_TEST_CHECK_H
#define LEDGER_TEST_CHECK_H

#include <stdio.h>

extern int test_failures;

#define CHECK(cond)                                                      \
    do {                                                                 \
        if (!(cond)) {                                                   \
            printf("FAIL %s:%d: %s\n", __FILE__, __LINE__, #cond);       \
            test_failures++;                                             \
        }                                                                \
    } while (0)

#define CHECK_CENTS(actual, expected)                                                        \
    do {                                                                                     \
        long a_ = (long)(actual), e_ = (long)(expected);                                     \
        if (a_ != e_) {                                                                      \
            printf("FAIL %s:%d: %s == %ld (got %ld)\n", __FILE__, __LINE__, #actual, e_, a_); \
            test_failures++;                                                                 \
        }                                                                                    \
    } while (0)

void test_money(void);
void test_date(void);
void test_csv(void);
void test_fmt(void);
void test_report(void);

#endif
