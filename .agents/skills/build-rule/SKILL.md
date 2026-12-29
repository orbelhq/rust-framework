---
name: build-rule
description: Builds a numbered rule of Orbel 4.0 in this core, from its text to its proof. Use before you add or change anything in the code or the tests, also for a small correction.
---

# Build a rule

`AGENTS.md` says what the code must be. This says in which order to work, so that nothing is invented and nothing is
forgotten. Do one rule after the other, never all of them at the end.

1. **Copy the rule.** Take its number and its exact text from the page that your task names. When you cannot open the
   page, stop and ask for it: a rule is never written from memory.
2. **Turn each sentence into a test name.** A sentence without a test is not built. A test without a sentence is
   something that nobody asked for. When a sentence can be read in two ways, ask which one is right.
3. **Challenge what a project will see.** For each new name or behavior, follow `challenge-api`.
4. **Open the source** of each outside function, option, RFC and package that you will use: the code of the crate in
   `~/.cargo/registry/`, or the official page. Keep the link.
5. **Write one test and run it.** It must fail, and for the reason that its name says.
6. **Write the least code** that makes it pass, then run the tests again.
7. **Run the checks** of `AGENTS.md`, and correct the cause of the first refusal.
8. Start again at 5 for the next sentence.

When a rule or a limit blocks you and no better design exists, stop. Say which one, show the code, and say what you
would need. The answer changes the rule for everyone, or changes your design. Go on with the rest of the task.

At the end, follow `review-change`, then give this table with your change:

| Rule | Sentence | Where the code does it | Test that proves it |
| --- | --- | --- | --- |

Below it, write each command that you ran with its last line, then what is not checked.
