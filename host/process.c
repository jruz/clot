#include "process.h"
#include <stdarg.h>
#include <stdio.h>

_Noreturn void fail(const char *format, ...) {
    va_list args;
    va_start(args, format);
    vfprintf(stderr, format, args);
    va_end(args);
    fputc('\n', stderr);
    exit(EXIT_FAILURE);
}

static void spawn(const char *dir, char **args, char **output) {
    GError *error = NULL;
    int status;
    if (!g_spawn_sync(dir, args, NULL, G_SPAWN_CHILD_INHERITS_STDIN, NULL, NULL,
                      output, NULL, &status, &error) ||
        !g_spawn_check_wait_status(status, &error))
        fail("%s: %s", args[0], error->message);
}

char *capture(const char *dir, char **args) {
    char *output;
    spawn(dir, args, &output);
    size_t length = strlen(output);
    if (length && output[length - 1] == '\n') output[length - 1] = '\0';
    return output;
}

void run(const char *dir, char **args) {
    spawn(dir, args, NULL);
}
