#include <regex.h>
#include <stdint.h>
#include <stdlib.h>

int64_t clot_regex_captures(const char *input, const char *pattern, uint64_t *offsets, size_t capacity) {
    regex_t regex;
    if (regcomp(&regex, pattern, REG_EXTENDED) != 0) return -1;
    size_t count = regex.re_nsub + 1;
    regmatch_t *matches = count <= capacity / 2 ? calloc(count, sizeof(*matches)) : NULL;
    if (!matches) {
        regfree(&regex);
        return -2;
    }
    int status = regexec(&regex, input, count, matches, 0);
    regfree(&regex);
    if (status == 0) {
        for (size_t i = 0; i < count; i++) {
            offsets[2 * i] = matches[i].rm_so;
            offsets[2 * i + 1] = matches[i].rm_eo;
        }
    }
    free(matches);
    if (status == REG_NOMATCH) return 0;
    return status == 0 ? (int64_t)count : -2;
}
