#ifndef KV_H
#define KV_H

#include <stddef.h>

#define KV_MAX_PAIRS 32
#define KV_KEY_LEN 32
#define KV_VALUE_LEN 64

struct kv_pair {
    char key[KV_KEY_LEN];
    char value[KV_VALUE_LEN];
};

struct kv_store {
    struct kv_pair pairs[KV_MAX_PAIRS];
    size_t count;
};

void kv_init(struct kv_store *store);
/* Returns 0 on success, -1 if the store is full or the key/value is too long. */
int kv_set(struct kv_store *store, const char *key, const char *value);
/* Returns the stored value, or NULL if the key is not present. */
const char *kv_get(const struct kv_store *store, const char *key);

#endif
