#include "ember.h"

int test_burns(void) {
    ember_t e = {1};
    return ember_burn(&e) == EMBER_LIMIT;
}
