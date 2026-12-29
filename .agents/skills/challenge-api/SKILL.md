---
name: challenge-api
description: Challenges a name or a behavior that a project will see, such as a class, a method, a setting, an error code or a header, before anyone writes it. Use as soon as somebody proposes, asks for, adds, changes or renames one, also when it is only an idea and when the request looks clear.
---

# Challenge what a project will see

A bad name costs nothing today, and breaks every project the day it changes. So challenge the idea, not the code, and do
not defend it because somebody asked for it.

Write first the Rust lines that a project would write, with real values. Then answer each question on these lines, with
what you read or ran:

1. **Who needs it?** Name the sentence of the rule or of the request. Does the language, or another part of this core,
   already do it? What depends on the business of one project stays in that project.
2. **Is it clear alone?** Give the lines, and nothing else, to an agent that does not know your work. Ask what each word
   does, what it receives and what it gives back. A wrong or hesitant answer is a wrong name, even when the name is
   correct English. If you cannot start one, say that nobody checked it.
3. **Can it be read in two ways?** Look for two values side by side that can be swapped or read as one, a `true` or
   `false` whose meaning is not written, and a noun that could be a thing or an action.
4. **Does it look like its neighbors?** List what projects can already use around it. The same thing has the same word,
   two near words never name two things, and a word of the language or of a known library keeps its meaning.
5. **What does the simplest project write?** Without any choice, it gets the safe behavior. Ask for one more line only
   when the project alone knows the answer.
6. **Can it be undone?** What is opened, added or switched on has its opposite, with the matching word.
7. **What if it is used badly?** Try nothing, a wrong value, twice, two calls at once, and the outside service down. The
   error says what to write instead.
8. **And the four other languages?** What does not depend on the language, such as an error code, a header or a setting,
   is the same everywhere. The rest follows the habits of Rust.

Then give, in this order:

- What does not hold: the line, the question, and what somebody would understand by mistake. When everything holds, say
  "nothing to change" and stop there: do not invent a fault.
- Otherwise, two or three other forms, each as the line that a project would write. For each one, name where the word
  comes from, and open that page or that source.
- The one that you recommend, and what remains uncertain.

A name that a project writes or receives is a decision: propose, and wait for the answer before you write it. When a
rule already gives the name, keep it and say what bothers you.
