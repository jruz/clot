#include <curl/curl.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

typedef struct {
    unsigned char *data;
    size_t size, capacity, limit;
} Buffer;

typedef struct {
    struct curl_slist *headers;
    Buffer fields, body;
} Request;

Request *clot_http_new(void) {
    Request *r = calloc(1, sizeof(*r));
    if (r) {
        r->fields.limit = 256 * 1024;
        r->body.limit = 16 * 1024 * 1024;
    }
    return r;
}

void clot_http_free(Request *r) {
    curl_slist_free_all(r->headers);
    free(r->fields.data);
    free(r->body.data);
    free(r);
}

bool clot_http_header(Request *r, const char *line) {
    struct curl_slist *list = curl_slist_append(r->headers, line);
    if (!list) return false;
    r->headers = list;
    return true;
}

static size_t append(char *data, size_t size, size_t count, void *target) {
    Buffer *b = target;
    if (size != 1 || count > b->limit - b->size) return 0;
    if (!count) return 0;
    if (b->size + count > b->capacity) {
        size_t capacity = 2 * (b->size + count);
        if (capacity > b->limit) capacity = b->limit;
        unsigned char *next = realloc(b->data, capacity);
        if (!next) return 0;
        b->data = next;
        b->capacity = capacity;
    }
    memcpy(b->data + b->size, data, count);
    b->size += count;
    return count;
}

static size_t header(char *data, size_t size, size_t count, void *target) {
    Buffer *fields = target;
    if (count >= 5 && !memcmp(data, "HTTP/", 5)) fields->size = 0;
    return append(data, size, count, fields);
}

#define SET(option, value) if (curl_easy_setopt(c, CURLOPT_##option, value) != CURLE_OK) goto done

uint64_t clot_http_send(Request *r, const char *url, const char *method, const char *body,
                        size_t length, uint64_t timeout_ms,
                        uint64_t *fields_size, uint64_t *body_size) {
    CURL *c = curl_easy_init();
    if (!c) return 0;
    long status = 0;
    SET(URL, url);
    SET(PROTOCOLS_STR, "http,https");
    SET(FOLLOWLOCATION, 0L);
    SET(SSL_VERIFYPEER, 1L);
    SET(SSL_VERIFYHOST, 2L);
    SET(NOSIGNAL, 1L);
    SET(TIMEOUT_MS, (long)timeout_ms);
    SET(HTTPHEADER, r->headers);
    SET(HEADERFUNCTION, header);
    SET(HEADERDATA, &r->fields);
    SET(WRITEFUNCTION, append);
    SET(WRITEDATA, &r->body);
    SET(CUSTOMREQUEST, method);
    if (length || strcmp(method, "GET") != 0) {
        SET(POSTFIELDSIZE_LARGE, (curl_off_t)length);
        SET(POSTFIELDS, length ? body : "");
    }
    if (curl_easy_perform(c) == CURLE_OK) {
        if (curl_easy_getinfo(c, CURLINFO_RESPONSE_CODE, &status) != CURLE_OK) status = 0;
        *fields_size = r->fields.size;
        *body_size = r->body.size;
    }
done:
    curl_easy_cleanup(c);
    return status;
}

bool clot_http_copy(Request *r, unsigned char *fields, size_t n, unsigned char *body, size_t m) {
    if (n != r->fields.size || m != r->body.size) return false;
    if (n) memcpy(fields, r->fields.data, n);
    if (m) memcpy(body, r->body.data, m);
    return true;
}
