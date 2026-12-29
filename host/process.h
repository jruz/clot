#pragma once

#include <glib.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

_Noreturn void fail(const char *format, ...) G_GNUC_PRINTF(1, 2);
char *capture(const char *dir, char **args);
void run(const char *dir, char **args);
#define git(dir, ...) capture(dir, (char *[]){GIT, __VA_ARGS__, NULL})
#define execute(dir, ...) run(dir, (char *[]){__VA_ARGS__, NULL})
