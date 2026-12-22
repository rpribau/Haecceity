#ifndef EMBER_H
#define EMBER_H

#define EMBER_MAX(a, b) ((a) > (b) ? (a) : (b))
#define EMBER_LIMIT 10

struct ember {
    int heat;
};
typedef struct ember ember_t;
enum glow { GLOW_DIM, GLOW_BRIGHT };
union spark {
    int i;
    float f;
};

int ember_burn(ember_t *e);
int brasa_ñ(void);

#endif
