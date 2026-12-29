#include "process.h"
#include <errno.h>
#include <json-c/json.h>
#include <sys/stat.h>
#include <yaml.h>

static gboolean exists(const char *path) {
    struct stat info;
    if (!lstat(path, &info)) return TRUE;
    if (errno == ENOENT) return FALSE;
    fail("%s: %s", path, strerror(errno));
}

static char *relative_path(const char *base, const char *entry) {
    if (!*entry || g_path_is_absolute(entry) || strpbrk(entry, ",\"\r\n") ||
        g_regex_match_simple("(^|/)\\.\\.(/|$)", entry, 0, 0))
        fail("Expected a relative path under %s: %s", base, entry);
    char *path = g_canonicalize_filename(entry, base);
    if (!strcmp(base, path)) fail("Cannot mount all of %s", base);
    return path;
}

static void bind_readonly(GPtrArray *args, char *source, char *target) {
    g_ptr_array_add(args, "--mount");
    g_ptr_array_add(args, g_strdup_printf("type=bind,src=%s,dst=%s,readonly", source, target));
}

static const char *scalar(yaml_node_t *node) {
    if (!node || node->type != YAML_SCALAR_NODE ||
        node->data.scalar.length != strlen((char *)node->data.scalar.value))
        fail("Invalid Ager manifest entry.");
    return (char *)node->data.scalar.value;
}

static void mask_entries(GPtrArray *args, char *root, char *manifest) {
    FILE *file = fopen(manifest, "r");
    if (!file) fail("%s: %s", manifest, strerror(errno));
    yaml_parser_t parser;
    yaml_document_t doc;
    if (!yaml_parser_initialize(&parser)) fail("Cannot initialize YAML parser.");
    yaml_parser_set_input_file(&parser, file);
    if (!yaml_parser_load(&parser, &doc)) fail("%s: %s", manifest, parser.problem);
    yaml_node_t *mapping = yaml_document_get_root_node(&doc);
    if (!mapping || mapping->type != YAML_MAPPING_NODE) fail("Invalid manifest: %s", manifest);
    yaml_node_t *entries = NULL;
    for (yaml_node_pair_t *p = mapping->data.mapping.pairs.start; p < mapping->data.mapping.pairs.top; p++) {
        if (strcmp(scalar(yaml_document_get_node(&doc, p->key)), "entries")) continue;
        if (entries) fail("Duplicate entries key in %s", manifest);
        entries = yaml_document_get_node(&doc, p->value);
    }
    if (!entries || entries->type != YAML_SEQUENCE_NODE) fail("Expected entries list in %s", manifest);
    for (yaml_node_item_t *i = entries->data.sequence.items.start; i < entries->data.sequence.items.top; i++) {
        const char *entry = scalar(yaml_document_get_node(&doc, *i));
        if (exists(relative_path(root, entry)))
            bind_readonly(args, "/dev/null", relative_path("/app", entry));
    }
    yaml_document_delete(&doc);
    if (!yaml_parser_load(&parser, &doc) || yaml_document_get_root_node(&doc))
        fail("Expected one document in %s", manifest);
    yaml_document_delete(&doc);
    yaml_parser_delete(&parser);
    fclose(file);
}

static const char *string_value(json_object *obj, const char *key) {
    if (!json_object_is_type(obj, json_type_string) ||
        (size_t)json_object_get_string_len(obj) != strlen(json_object_get_string(obj)))
        fail("sandbox.json: expected a string for %s", key);
    return json_object_get_string(obj);
}

static void home_mounts(GPtrArray *args, char *home, json_object *dirs) {
    if (!json_object_is_type(dirs, json_type_array))
        fail("sandbox.json: readonlyHomeDirectories must be a list of strings");
    for (size_t i = 0; i < json_object_array_length(dirs); i++) {
        const char *entry = string_value(json_object_array_get_idx(dirs, i), "readonlyHomeDirectories");
        char *path = relative_path(home, entry);
        if (!exists(path)) continue;
        char *source = realpath(path, NULL);
        if (!source || !g_str_has_prefix(source, g_strconcat(home, "/", NULL)) || strpbrk(source, ",\"\r\n"))
            fail("Cannot mount %s outside HOME", path);
        bind_readonly(args, source, path);
    }
}

void configured_mounts(GPtrArray *args, char *root, char *home) {
    char *path = g_build_filename(root, "sandbox.json", NULL);
    if (!exists(path)) return;
    char *data;
    gsize length;
    GError *error = NULL;
    if (!g_file_get_contents(path, &data, &length, &error)) fail("%s", error->message);
    json_tokener *parser = json_tokener_new();
    json_tokener_set_flags(parser, JSON_TOKENER_STRICT | JSON_TOKENER_VALIDATE_UTF8);
    if (length > G_MAXINT || memchr(data, 0, length)) fail("Invalid sandbox.json");
    json_object *config = json_tokener_parse_ex(parser, data, length);
    if (!json_object_is_type(config, json_type_object)) fail("sandbox.json: expected a JSON object");
    json_object_object_foreach(config, key, value) {
        if (!strcmp(key, "readonlyHomeDirectories")) home_mounts(args, home, value);
        else if (!strcmp(key, "agerManifest")) mask_entries(args, root, relative_path(root, string_value(value, key)));
        else fail("sandbox.json: unsupported key: %s", key);
    }
    json_tokener_free(parser);
    json_object_put(config);
    g_free(data);
}
