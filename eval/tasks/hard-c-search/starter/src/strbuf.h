#ifndef LEDGER_STRBUF_H
#define LEDGER_STRBUF_H

#include <stddef.h>

struct strbuf {
    char *data;
    size_t len;
    size_t cap;
};

void strbuf_init(struct strbuf *sb);
void strbuf_free(struct strbuf *sb);
void strbuf_append(struct strbuf *sb, const char *s);
/* printf-style append. */
void strbuf_appendf(struct strbuf *sb, const char *fmt, ...);

#endif
