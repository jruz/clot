(function_declaration name: (identifier) @name) @definition.function
(extern_declaration name: (identifier) @name) @definition.function
(type_declaration name: (identifier) @name) @definition.type
(newtype_declaration name: (identifier) @name) @definition.type
(enum_declaration name: (identifier) @name) @definition.type
(call function: (identifier) @name) @reference.call
(call function: (access property: (identifier) @name)) @reference.call
(command name: (identifier) @name) @reference.call
(call_pattern name: (identifier) @name) @reference.call
