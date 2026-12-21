#include "kv.h"

#include <string.h>

void kv_init(struct kv_store *store) {
    memset(store, 0, sizeof *store);
}

int kv_set(struct kv_store *store, const char *key, const char *value) {
    if (strlen(key) >= KV_KEY_LEN || strlen(value) >= KV_VALUE_LEN) {
        return -1;
    }
    for (size_t i = 0; i < store->count; i++) {
        if (strcmp(store->pairs[i].key, key) == 0) {
            strcpy(store->pairs[i].value, value);
            return 0;
        }
    }
    if (store->count == KV_MAX_PAIRS) {
        return -1;
    }
    strcpy(store->pairs[store->count].key, key);
    strcpy(store->pairs[store->count].value, value);
    store->count++;
    return 0;
}

const char *kv_get(const struct kv_store *store, const char *key) {
    for (size_t i = 0; i < store->count; i++) {
        if (strcmp(store->pairs[i].key, key) == 0) {
            return store->pairs[i].value;
        }
    }
    return NULL;
}
