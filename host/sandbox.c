#include "process.h"
#include <errno.h>
#include <gio/gio.h>
#include <json-c/json.h>
#include <stdio.h>

void configured_mounts(GPtrArray *args, char *root, char *home);

static char *commands[] = {"rustc", "cargo", "ocamlc", "ocamlopt", "blood", "cc", "hyperfine",
                           "sh", "time", "./bin/clot", "./bin/clot-musl", NULL};

static char *image_for(char *root, gboolean force, gboolean report) {
    char *file = g_build_filename(root, "Dockerfile.clot", NULL);
    char *contents;
    gsize size;
    GError *error = NULL;
    if (!g_file_get_contents(file, &contents, &size, &error)) fail("%s", error->message);
    if (size > G_MAXINT || memchr(contents, 0, size)) fail("Invalid %s", file);
    json_object *value = json_object_new_string_len(contents, size);
    const char *encoded = json_object_to_json_string_ext(value, JSON_C_TO_STRING_NOSLASHESCAPE);
    char *key = g_strdup_printf("[%s,{}]", encoded);
    char *hash = g_compute_checksum_for_string(G_CHECKSUM_SHA256, key, -1);
    char *image = g_strdup_printf("sandbox-clot:%.16s", hash);
    char *lookup[] = {DOCKER, "image", "ls", "--quiet", "--filter", g_strconcat("reference=", image, NULL), NULL};
    gboolean build = force || !*capture(NULL, lookup);
    if (build) {
        GSubprocess *proc = g_subprocess_new(G_SUBPROCESS_FLAGS_STDIN_PIPE,
                                             &error, DOCKER, "build", "--tag", image, "-", NULL);
        if (!proc || !g_subprocess_communicate(proc, g_bytes_new_static(contents, size), NULL, NULL, NULL, &error) ||
            !g_subprocess_wait_check(proc, NULL, &error)) fail("docker build: %s", error->message);
    }
    if (report) fprintf(stderr, "sandbox: image clot %s\n", build ? "built" : "is up to date");
    return image;
}

static void launch(char *root, char **options, char **command) {
    char *home = getenv("HOME");
    if (!home || !g_path_is_absolute(home) || !strcmp(home, "/") || strpbrk(home, ",\"\r\n:") || strpbrk(root, ",\"\r\n"))
        fail("Invalid HOME or project mount path.");
    char *cwd = g_get_current_dir();
    if (!g_str_equal(root, cwd) && !g_str_has_prefix(cwd, g_strconcat(root, "/", NULL)))
        fail("Run sandbox from inside the project.");
    char *flags[] = {
        DOCKER, "run", "--interactive", "--rm", "--user", g_strdup_printf("%u:%u", getuid(), getgid()),
        "--read-only", "--cap-drop", "ALL", "--security-opt", "no-new-privileges",
        "--tmpfs", "/tmp:exec", "--tmpfs", home, "--env", g_strconcat("HOME=", home, NULL),
        "--env", "TMPDIR=/tmp", "--env", "REVISION", "--env", "CARGO_HOME=/app/tmp/cargo",
        "--mount", g_strdup_printf("type=bind,src=%s,dst=/app", root),
        "--workdir", g_strconcat("/app", cwd + strlen(root), NULL)
    };
    GPtrArray *args = g_ptr_array_new();
    for (size_t i = 0; i < G_N_ELEMENTS(flags); i++) g_ptr_array_add(args, flags[i]);
    if (isatty(STDIN_FILENO) && isatty(STDOUT_FILENO)) g_ptr_array_add(args, "--tty");
    configured_mounts(args, root, home);
    for (; options < command - 1; options++) g_ptr_array_add(args, *options);
    g_ptr_array_add(args, image_for(root, FALSE, FALSE));
    for (; *command; command++) g_ptr_array_add(args, *command);
    g_ptr_array_add(args, NULL);
    execv(DOCKER, (char **)args->pdata);
    fail("docker run: %s", strerror(errno));
}

int main(int argc, char **argv) {
    if (argc == 1 || !strcmp(argv[1], "--help") || !strcmp(argv[1], "-h")) {
        printf("Usage: sandbox [DOCKER OPTIONS --] COMMAND [ARGS...]\n"
               "       sandbox build [--force]\nCommands: %s\n", g_strjoinv(", ", commands));
        return 0;
    }
    if (!strcmp(argv[1], "build")) {
        if (argc > 3 || (argc == 3 && strcmp(argv[2], "--force"))) fail("Usage: sandbox build [--force]");
        puts(image_for(git(NULL, "rev-parse", "--show-toplevel"), argc == 3, TRUE));
        return 0;
    }
    char **command = argv + 1;
    if (!g_strv_contains((const char *const *)commands, *command)) {
        while (*command && strcmp(*command, "--")) command++;
        if (!*command) fail("sandbox: unknown command: %s", argv[1]);
        command++;
        if (!*command || !g_strv_contains((const char *const *)commands, *command))
            fail("Expected a supported command after --. See sandbox --help.");
    }
    launch(git(NULL, "rev-parse", "--show-toplevel"), argv + 1, command);
}
