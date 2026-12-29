mod worktrees '.just/worktrees.just'

compiler-compare:
    nu scripts/compare.nu

execution-compare:
    nu scripts/compare-execution.nu

setup:
    mkdir -p bin tmp
