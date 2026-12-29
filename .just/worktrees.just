set working-directory := '..'

[positional-arguments]
add NAME BASE:
    worktrees add "$@"

list:
    worktrees list

[positional-arguments]
[arg('delete-remote', long='delete-remote', value='--delete-remote')]
merge NAME TITLE delete-remote='':
    worktrees merge "$1" "$2" ${3:+"$3"}

[positional-arguments]
[arg('delete-remote', long='delete-remote', value='--delete-remote')]
remove NAME delete-remote='':
    worktrees remove "$1" ${2:+"$2"}
