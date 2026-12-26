---
type: index
summary: The code patterns this workspace uses, listed by what you are writing.
created_date: 2026-12-26
updated_date: 2026-12-26
---

# Design patterns

These pages are for an agent or developer changing the Rust workspace.

## Operations and errors

- [Command](command.md): how an operation is registered and dispatched, and the steps to add one.
- [Workspace error boundaries](error_translation.md): which error type to return, and where an adapter translates it.

## Types and resources

- [Newtype wrapper](newtype.md): when to wrap a primitive in a type that validates it.
- [RAII guard](raii_guard.md): how to tie cleanup to a scope.

## Tests

- [Sibling tests directory](test_layout.md): where a unit test goes, and what it may reach.
