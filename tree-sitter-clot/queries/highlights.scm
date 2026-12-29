(identifier) @variable
(comment) @comment
[(string) (multiline_string) (url)] @string
(number) @number
(boolean) @constant.builtin
(wildcard) @variable.builtin
(flag) @constant

["import" "as" "pub" "fn" "extern" "type" "newtype" "enum" "where"
 "let" "match" "test" "mock" "assert" "called" "timeout"] @keyword
["=" "==" "!=" "is" "|" "?" "=>" "->"] @operator
["(" ")" "{" "}" "[" "]" "<" ">"] @punctuation.bracket
["," ":" "."] @punctuation.delimiter

(import_declaration alias: (identifier) @module)
(call_pattern module: (identifier) @module)
(type_reference module: (identifier) @module)
(type_declaration name: (identifier) @type)
(newtype_declaration name: (identifier) @type)
(enum_declaration name: (identifier) @type)
(type_reference name: (identifier) @type)
(record type: (identifier) @type)
(variant name: (identifier) @constructor)
(field_declaration name: (identifier) @property)
(field name: (identifier) @property)
(access property: (identifier) @property)

(function_declaration name: (identifier) @function)
(extern_declaration name: (identifier) @function)
(newtype_declaration validator: (identifier) @function)
(command name: (identifier) @function)
(call function: (identifier) @function)
(call function: (access property: (identifier) @function))
(mock command: (identifier) @function)
(mock module: (identifier) @module)
(mock replacement: (identifier) @module)
(call_pattern name: (identifier) @function)
(stage . (identifier) @function)
["from" "to" "map" "filter" "par_map" "par_map_settled" "join" "split"
 "contains" "starts_with" "ends_with" "replace"] @function.builtin
(parameter name: (identifier) @variable.parameter)
(closure parameter: (identifier) @variable.parameter)
