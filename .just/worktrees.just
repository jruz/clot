set working-directory := '..'

[positional-arguments]
add name base:
    worktrees add "$@"

list:
    worktrees list

[positional-arguments]
[arg('delete-remote', long='delete-remote', value='--delete-remote')]
merge name title delete-remote='':
    worktrees merge "$1" "$2" ${3:+"$3"}

[positional-arguments]
[arg('delete-remote', long='delete-remote', value='--delete-remote')]
remove name delete-remote='':
    worktrees remove "$1" ${2:+"$2"}
