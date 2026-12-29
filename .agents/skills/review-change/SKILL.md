---
name: review-change
description: Reviews a change of this core for what the tools cannot see, such as an invented behavior, a test that proves nothing, or a limit that was gone around. Use before each commit and each pull request.
---

# Review a change

The checks already refuse sizes, types, forbidden words and silenced tools. Read `git status --short`,
`git diff origin/4.x` and each new file, then look for the rest in this order:

1. **Invented.** For each new type, public function, setting, error code and header: which sentence of which rule asks
   for it? Without a sentence, take it away. Can a line, a parameter or a file go away without losing anything?
2. **From memory.** For each outside function, option and package: where did you read it? Open it again when you do not
   know.
3. **A test that proves nothing.** For each new test, change the line of the code that it protects, run it, and put the
   line back. It must fail. A pattern that finds nothing, an empty list and an ignored error all pass in silence.
4. **Gone around.** Did a limit make the code harder to read: a step that has no meaning of its own, a module that only
   holds the rest, a tuple that carries named things? Improve the design. Then take each principle of `AGENTS.md`, and
   name the one that you doubt.
5. **A capability that needs another one.** For each new name of another capability: by its name and by what it is for,
   does this capability need the other one? A capability has its own errors: only `domain` has the refusals of a
   business, and `http` decides what a caller receives. A new line in the list that the tests hold is a decision: say
   why it is there.
6. **Hard to read.** Look for a type that mixes several families of methods, a name that could mean something else, and
   a line that does several things. Give each family its own `impl` block, and each step of a long line a name. A type
   that has two roles becomes two types.
7. **Cost.** Count the queries and the loops for 1,000 times more rows.
8. **Nothing answers.** For each call to a database or a service: what happens when it accepts the call, then never
   answers? Name the limit of time that stops it, and the test that freezes a real database or service. A closed port
   proves nothing here: it answers at once.
9. **Names.** Give the new names, without the code, to an agent that does not know the change, and ask what each one
   does. If you cannot start one, look for the names that you had to open a file to understand. Replace each name that
   was not clear, by the order that `AGENTS.md` gives. A name that a project writes or receives goes through
   `challenge-api`.
10. **Roles and comments.** Say what each type does in one sentence, without "and". Take each comment away: does a
    reader now get something wrong, or does a project no longer know what a method is for? Without a yes, it stays away.
11. **What was said.** Does each "it works" have a command and its answer? Otherwise write "not checked".

Give a list, the most serious first: file, line, what is wrong, how to correct it. Say "nothing to correct" when it is
so: do not invent a fault. Save `git diff` in a temporary file before step 3: it must be the same at the end of the
review. Then review the corrections, as a new change, until there is nothing to correct: a correction can break
something else.
