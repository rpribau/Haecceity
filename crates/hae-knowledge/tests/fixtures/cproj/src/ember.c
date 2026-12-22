#include "ember.h"
#include <stdio.h>

static int ember_stoke(struct ember *e) { return e->heat + 1; }

int ember_burn(ember_t *e) {
    return EMBER_MAX(ember_stoke(e), EMBER_LIMIT);
}

int brasa_ñ(void) { return 0; }
