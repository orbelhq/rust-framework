# Write the core of Orbel for Rust

This repository is the core: the difficult work that people who build an API never see. It is not the
[skeleton](https://github.com/orbelhq/rust) that they receive. These rules have no exception. When one of them blocks
you, stop and say so: it changes for everyone, or not at all.

## Never invent
- The rules of Orbel 4.0 decide what the core does, and your task names those that it builds. What they do not say does
  not exist: ask. If you cannot read them, ask.
- Open the source or the official documentation before you use a function, an option, an RFC or a package. Never write
  one from memory.
- Say what you ran and what it answered. What you did not run is "not checked", never "it works".
- Do what was asked, and nothing more: no option, no hook, no file "for later".

## The limits
The CI refuses what goes over, in the code and in the tests. The way out is a better design: the tricks of the last
column are refused too, by the CI or by the reader.

| Limit | When you reach it | Never |
| --- | --- | --- |
| 3 parameters; 7 to create a value | Name the value that groups those that go together, or split the function by responsibility | A map of named fields, a tuple, a field set before the real call |
| 30 lines in a function | Name one of its steps after what it does | `part1()` and `part2()`, two statements on one line |
| 2 levels of nesting | Send the abnormal case out first, or name the inner block | The same nesting hidden in closures |
| 10 paths, cognitive complexity of 15 | A `match`, an enum, or one function for each case | A long condition moved to a variable |
| 200 lines in a file | It has two reasons to change: the second gets its own module | A module that only holds the rest |
| 100 characters in a line, comments and texts included | Name a part of it, or write a shorter sentence | A name cut short |

A struct has no limit of fields. `self` is not counted as a parameter. Blank lines and comments do not count towards the
length of a function or a file. The unit tests of a file have their own 200 lines.

No `#[allow]`, `#[expect]`, `let _ =` in the place of an error, local configuration or `#[ignore]`.

## Where things go
- `src/lib.rs` says what a project can use, and nothing else. The rest is `pub(crate)`.
- `src/domain/` is what the business of a project uses. It knows only Rust: no database, no HTTP, no clock, no
  chance, and nothing else of the core.
- `src/<capability>/` is the rest: `action`, `routing`, `validation`, `http`, `persistence`, `jobs`, `security`,
  `observability`, `files`, `notifications`, `app`, `extension`, `config`, `command`, `testing`. A module is a file,
  `jobs.rs`, then a folder of the same name beside it when it grows. A new capability is a decision: ask.
- `macros/` is the small crate of the derives, `migrations/` the tables of the core, `tests/` the tests seen from
  outside. Unit tests stay in the file that they test.
- Each capability has its own errors. Outside `domain`, none of them is a refusal of the business, such as a conflict. A
  capability uses another one only when the list in the tests allows it. The first pull request with code adds that
  list.
- The core knows no business, and never the skeleton.
- The standard library first, then a well-known crate, then our code. A new dependency is a decision: ask.

## Design
| Principle | Here, it means |
| --- | --- |
| Single responsibility | You can say what a type or a module does in one sentence, without "and" |
| Open/closed | A new database or provider is a new type behind the same trait, not one more `if` in five files |
| Liskov substitution | A type keeps every promise of its trait: no "not supported", no caller that asks which one it has |
| Interface segregation | A trait has only the methods that its caller calls |
| Dependency inversion | `new` receives what it needs. No global or thread-local state |
| Don't repeat yourself, single source of truth | A rule, a number or a name is written once. The rest reads it |
| Rule of three | Two pieces that look alike may stay apart. The third time, name what they share |
| Keep it simple | You can follow a request from its route to the database by reading the code |
| You aren't gonna need it | A trait has two implementations today, or hides what is outside. Otherwise it is a struct |
| Separation of concerns | SQL stays in `persistence` and the stores, HTTP in `http` |
| Law of Demeter | A method talks to what it holds, not to `a.b().c()`. The chain of an iterator or of an `Option` is one value |
| Tell, don't ask | The object that has the data decides. Do not read its state to decide for it |
| Command-query separation | A method changes something or answers. Never both, unless atomicity needs it: say why |
| Composition over inheritance | A struct holds what it uses. No `Deref` that imitates a parent class |
| Least privilege | Everything is private, then `pub(crate)`, until somebody needs it. What a project can call is small, and listed |
| Fail fast | A wrong setting stops the start. A wrong value is refused where it enters. No error is swallowed |
| Least astonishment | The name says everything that the method does, side effects included |
| Boy scout rule | Leave the code that you touch cleaner. The rest goes in another pull request |
| No premature optimization | Choose the right algorithm first. Any other speed-up comes with a measure, before and after |

## Cost
- Know the cost of what you write, in time and in memory, for `n` rows or `n` fields. Look up by key rather than search
  a list inside a loop: O(n), not O(n²).
- A number of queries never depends on a number of rows. Read together what is used together.
- Nothing grows without a limit: a list has a maximum, a large set is read in batches, a cache has a size and an end.
- What only depends on the code, such as routes, is computed once, at the start.
- A function that reads rows has a test that counts its queries with 10 and with 1,000 rows, and finds the same number.
  When a cost is not linear and cannot be, a comment gives it and says why.

## Rust
- The [API Guidelines](https://rust-lang.github.io/api-guidelines/) decide. Write Rust, never PHP or Java in Rust.
- An error is a value: `Result`, `?`, an enum for each kind of failure, and `From` to go from one to the other. No
  `unwrap`, `expect`, `panic!` or index that can stop the process.
- An identifier or an amount is a newtype, a state is an enum, and a `match` on it has no `_`: the compiler then shows
  each place to change.
- Borrow first. A `clone` has a reason, never "to please the compiler". No `unsafe`.
- `impl Trait` or a generic first, `Box<dyn Trait>` when the type is only known at run time. No `Box<dyn Any>`.
- A task has an owner, an end and a limit of time. Nothing that blocks runs in an async function, and no lock is held
  across an `.await`.
- No `f64` for an amount. No `serde_json::Value` that travels: read the unknown value at the edge, and give it a type
  there.
- Methods of the same theme stay together. When a type has several families of them, each one has its own `impl` block,
  with one theme. This never excuses a type that is too big: that one becomes several types.
- SQL is a fixed text, and each value a parameter. It runs on SQLite, MySQL and PostgreSQL.

## Names and comments
- Plain English, whole words: `quantity`, not `qty`. No `get_` before the name of a field: `order.id()`. `as_`, `to_`
  and `into_` say what a conversion costs. The same thing has the same name everywhere.
- No name is invented. Take the first word that fits: the one of a standard, then of the language, then of the business
  (here, the words of DDD), otherwise a common word that says what the thing does. Replace a name that nobody
  understands without opening the code. A name that a project writes or receives never changes without a decision: ask.
- Never Manager, Helper, Util, Common, Misc, Data, Impl, Base, even when a standard uses the word, nor a number that
  separates two versions.
- A number that means something is a constant with a name. A condition with several parts is a function with a name.
- No parameter that is true or false and chooses what a function does: write two functions, each with its name.
- A file reads from top to bottom: the most important first, then what it calls.
- The code explains itself: no comment by default, in the tests too. Before you write one, look for a better name. Keep
  it only for a reason that the code cannot show, and that a reader would get wrong without it. It is one short, precise
  sentence, in plain and correct English.
- Rust wants one sentence on each name that a project can use: it says what the name does not, with an `# Errors`
  section when it can fail. Nothing on what is `pub(crate)`. No documentation file that nobody asked for.

## Tests
- Write the test first, and see it fail for the right reason. A corrected bug keeps the test that shows it.
- A test names the behavior: `refuses_an_expired_token`. It checks what the caller sees, not how it is done.
- Test both sides of a limit, and the failure: a lost connection, a duplicate, two calls at once.
- A test checks one thing, and needs no other test before it. Every line of the code is run by a test, and the CI
  refuses the others. A test that checks nothing only hides them.
- Never change a test to make it pass, unless the rule itself changed. Then say it.

## Check
With [cargo-llvm-cov](https://github.com/taiki-e/cargo-llvm-cov), and the
[shared checks](https://github.com/orbelhq/.github) next to this repository:

```bash
git clone https://github.com/orbelhq/.github ../.github
../.github/checks/rust/check --fix
../.github/checks/coverage rust
```

Correct the cause of the first refusal, then start again until `check: OK`. A tool cannot judge the rest, so read your
own diff before you give it:

1. Can a line, a comment, a type or a parameter go away without losing anything?
2. Does each name, function, crate and RFC really exist? Where did you see it?
3. Does each principle above hold? Name the one that you doubt.
4. What does it cost with 1,000 times more rows?
5. Did you go around a limit instead of improving the design?
6. Is each new name clear alone? Give the new names, without the code, to an agent that does not know your work, and ask
   what each one does. Replace a name that it gets wrong.

Then say what changed, what you ran, and what remains uncertain. Merging and publishing belong to a maintainer.
