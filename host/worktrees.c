#include "process.h"
#include <errno.h>
#include <stdio.h>

static void list(void) {
    char **trees = g_strsplit(git(NULL, "worktree", "list", "--porcelain"), "\n\n", -1);
    for (; *trees; trees++) {
        char **lines = g_strsplit(*trees, "\n", -1);
        if (!lines[0] || g_strv_contains((const char *const *)lines, "bare")) continue;
        if (!g_str_has_prefix(lines[0], "worktree ")) fail("Unexpected Git worktree record.");
        char *path = lines[0] + strlen("worktree ");
        puts(path);
        fflush(stdout);
        execute(path, GIT, "--no-optional-locks", "status", "--short", "--branch");
    }
}

static char *worktree_path(char *name) {
    char *cwd = g_get_current_dir();
    if (strcmp(g_path_get_basename(cwd), "main") || strcmp(cwd, git(NULL, "rev-parse", "--show-toplevel")))
        fail("Run this recipe from the main worktree.");
    if (strcmp(git(NULL, "branch", "--show-current"), "main")) fail("Check out main first.");
    if (!strcmp(name, "main") || !g_regex_match_simple("^[a-z0-9]+(-[a-z0-9]+)*\\z", name, 0, 0))
        fail("Use a lowercase feature name separated by hyphens.");
    return g_canonicalize_filename(g_build_filename("..", name, NULL), cwd);
}

static void add(char *name, char *base) {
    char *path = worktree_path(name);
    if (!g_file_test("PLAN.md", G_FILE_TEST_IS_REGULAR)) fail("Create PLAN.md in main first.");
    char *start = "refs/heads/main";
    if (!strcmp(base, "remote")) {
        execute(NULL, GIT, "fetch", "origin", "refs/heads/main:refs/remotes/origin/main");
        start = "refs/remotes/origin/main";
    } else if (strcmp(base, "local")) {
        fail("Choose local or remote as the worktree base.");
    }
    execute(NULL, GIT, "worktree", "add", "--no-track", "-b", name, path, start);
    if (symlink("../main/PLAN.md", g_build_filename(path, "PLAN.md", NULL)))
        fail("Cannot link PLAN.md: %s", strerror(errno));
    execute(path, JUST, "setup");
}

static void clean(char *path) {
    if (*git(path, "status", "--porcelain", "--untracked-files=normal"))
        fail("Commit or stash changes in %s first.", path);
}

static char *head_of(char *path, char *name) {
    if (strcmp(path, git(path, "rev-parse", "--show-toplevel")) ||
        strcmp(git(path, "rev-parse", "--path-format=absolute", "--git-common-dir"),
               git(NULL, "rev-parse", "--path-format=absolute", "--git-common-dir")) ||
        strcmp(git(path, "branch", "--show-current"), name))
        fail("The worktree and branch must match the feature name.");
    clean(path);
    return git(path, "rev-parse", "HEAD");
}

static void cleanup(char *name, gboolean remote) {
    char *path = worktree_path(name);
    char *head = head_of(path, name);
    char *trailers = git(NULL, "log", "refs/heads/main", "--fixed-strings", "--grep",
                         g_strconcat("Worktree-Head: ", head, NULL),
                         "--format=%(trailers:key=Worktree-Head,valueonly)");
    if (!g_strv_contains((const char *const *)g_strsplit(trailers, "\n", -1), head))
        fail("Squash the current worktree commit into main first.");
    char *branch = g_strconcat("refs/heads/", name, NULL);
    if (remote && *git(NULL, "ls-remote", "--branches", "origin", branch)) {
        char *lease = g_strconcat("--force-with-lease=", branch, ":", head, NULL);
        execute(NULL, GIT, "push", lease, "--delete", "origin", branch);
    }
    execute(NULL, GIT, "worktree", "remove", path);
    execute(NULL, GIT, "update-ref", "-d", branch, head);
}

int main(int argc, char **argv) {
    if (argc == 1 || (argc == 2 && !strcmp(argv[1], "list"))) {
        list();
        return 0;
    }
    if (argc == 4 && !strcmp(argv[1], "add")) {
        add(argv[2], argv[3]);
        return 0;
    }
    gboolean merge = !strcmp(argv[1], "merge");
    int required = merge ? 4 : 3;
    gboolean remote = argc == required + 1 && !strcmp(argv[required], "--delete-remote");
    if ((!merge && strcmp(argv[1], "remove")) || (argc != required && !remote))
        fail("Usage: worktrees list | add NAME local|remote | merge NAME TITLE [--delete-remote] | remove NAME [--delete-remote]");
    char *name = argv[2];
    if (merge) {
        char *head = head_of(worktree_path(name), name);
        clean(".");
        execute(NULL, GIT, "merge", "--squash", "--ff-only", head);
        execute(NULL, GIT, "commit", "--message", argv[3], "--trailer", g_strconcat("Worktree-Head: ", head, NULL));
    }
    cleanup(name, remote);
}
