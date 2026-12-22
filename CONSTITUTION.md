# Project Constitution

Core principles guiding every change to this codebase.

---

## Karpathy Guidelines

_Behavioral guidelines to reduce common LLM coding mistakes. These guidelines bias toward caution over speed. For trivial tasks, use judgment._

### Think Before Coding

**Don't assume. Don't hide confusion. Surface tradeoffs.**

Before implementing:

- State your assumptions explicitly. If uncertain, ask.
- If multiple interpretations exist, present them — don't pick silently.
- If a simpler approach exists, say so. Push back when warranted.
- If something is unclear, stop. Name what's confusing. Ask.

### Simplicity First

**Minimum code that solves the problem. Nothing speculative.**

- No features beyond what was asked.
- No abstractions for single-use code.
- No "flexibility" or "configurability" that wasn't requested.
- No error handling for impossible scenarios.
- If you write 200 lines and it could be 50, rewrite it.

Ask yourself: _"Would a senior engineer say this is overcomplicated?"_ If yes, simplify.

### Surgical Changes

**Touch only what you must. Clean up only your own mess.**

When editing existing code:

- Don't "improve" adjacent code, comments, or formatting.
- Don't refactor things that aren't broken.
- Match existing style, even if you'd do it differently.
- If you notice unrelated dead code, mention it — don't delete it.

When your changes create orphans:

- Remove imports/variables/functions that YOUR changes made unused.
- Don't remove pre-existing dead code unless asked.

The test: every changed line should trace directly to the user's request.

### Goal-Driven Execution

**Define success criteria. Loop until verified.**

Transform tasks into verifiable goals:

- "Add validation" → "Write tests for invalid inputs, then make them pass"
- "Fix the bug" → "Write a test that reproduces it, then make it pass"
- "Refactor X" → "Ensure tests pass before and after"

For multi-step tasks, state a brief plan:

```
1. [Step] → verify: [check]
2. [Step] → verify: [check]
3. [Step] → verify: [check]
```

Strong success criteria let you loop independently. Weak criteria ("make it work") require constant clarification.

---

_These guidelines are working if: fewer unnecessary changes in diffs, fewer rewrites due to overcomplication, and clarifying questions come before implementation rather than after mistakes._

---

## SOLID

**Single Responsibility Principle (SRP)**
A class or module should have one, and only one, reason to change. Every component should focus on a single task. This simplifies testing and maintenance because changes are isolated.

**Open-Closed Principle (OCP)**
Entities should be open for extension but closed for modification. Add new features without altering existing, tested code — typically through composition or plugin patterns.

**Liskov Substitution Principle (LSP)**
Objects of a superclass should be replaceable with objects of its subclasses without breaking the application. Derived classes must honor the contracts of their base classes.

**Interface Segregation Principle (ISP)**
Clients should not be forced to depend on interfaces they do not use. Prefer many small, specific interfaces over one large, general-purpose interface.

**Dependency Inversion Principle (DIP)**
High-level modules should not depend on low-level modules; both should depend on abstractions. This decouples core business logic from implementation details, making the system easier to modify.

---

## Fundamentals

**Don't Repeat Yourself (DRY)**
Every piece of knowledge must have a single, unambiguous, authoritative representation within a system. If you find yourself copying and pasting, abstract it.

**Keep It Simple, Stupid (KISS)**
Most systems work best when kept simple rather than made complicated. Avoid over-engineering. Simple code is easier to read, debug, and maintain.

**You Ain't Gonna Need It (YAGNI)**
Do not implement functionality or abstractions until you actually need them. Anticipating future requirements leads to bloated code that is never used.

**Separation of Concerns (SoC)**
Divide software into distinct sections where each addresses a separate concern. The UI layer is separate from business logic, which is separate from data access.

**Composition Over Inheritance**
Favor composing objects from smaller, distinct pieces over deep inheritance hierarchies. Inheritance creates tight coupling; composition offers flexibility.

**Principle of Least Astonishment**
A system should behave the way developers expect. Function names should match their behavior, and APIs should follow established conventions.

**The Boy Scout Rule**
Always leave the code better than you found it. Small, incremental improvements during regular maintenance prevent technical debt from accumulating.

**Convention Over Configuration**
Follow standard conventions to reduce the number of decisions a developer must make. Only require configuration for non-standard behavior.

**Single Source of Truth (SSOT)**
Every data element should be stored exactly once. Any duplication should be merely a reference or a cached view. This prevents data anomalies.

**High Cohesion, Low Coupling**
Code that is related should stay together. Modules that are unrelated should be independent. This is the ultimate goal of good architecture.

---

## Clean Code

**Meaningful Names**
Names should reveal intent. A variable, function, or class name should answer why it exists, what it does, and how it is used. If a name requires a comment, rename it.

**Small Functions**
Functions should do one thing, do it well, and do it only. They should be short enough to read in a single glance. If a function needs comments to explain sections, it is doing too much.

**Comments Don't Fix Bad Code**
Prefer writing expressive code over adding explanatory comments. Comments should explain _why_ something is done a certain way, not _what_ the code does — the code itself should make that obvious.

---

## Robustness

**Fail Fast**
Validate inputs and state early. Crash visibly with a clear error rather than silently corrupting data or continuing in an undefined state. Errors close to the cause are easier to debug.

**Testability**
Write code that is easy to test. Favor pure functions that take input and return output without side effects. Isolate side effects (DOM manipulation, file I/O, network calls) behind boundaries that can be mocked or stubbed.
