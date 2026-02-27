# fparser → Rust Parser-Combinator Migration

## Project Overview

fparser is a ~65K-line pure-Python Fortran parser (BSD-3, STFC) supporting Fortran 2003/2008.
It uses recursive-descent with class-per-grammar-rule design. The goal is to refactor into a
high-performance Rust parser-combinator architecture using `winnow` and `logos` (modern nom fork).

## Repository Layout (Current Python)

```
src/fparser/
├── two/
│   ├── utils.py                  # Core: ALL base classes, matching, traversal
│   ├── symbol_table.py           # Global mutable SYMBOL_TABLES singleton
│   ├── parser.py                 # ParserFactory, dynamic subclass wiring
│   ├── pattern_tools.py          # Regex pattern helpers
│   ├── Fortran2003/
│   │   ├── __init__.py           # 740 lines of imports + DynamicImport monkey-patching
│   │   ├── base_classes.py       # 4809 lines — constraint classes, format descriptors
│   │   ├── generated_classes.py  # 1013 lines — 100+ boilerplate wrapper classes
│   │   ├── *_base_classes.py     # keyword_value, binary_op, unary_op, sequence, stmt bases
│   │   └── ...                   # 20 grammar modules
│   └── Fortran2008/              # 49 extension modules
├── common/
│   ├── readfortran.py            # Line reader, fixed/free form detection (~3K lines)
│   └── sourceinfo.py
├── one/                          # Legacy Fortran parser (deprecated)
├── api.py                        # Public API entry point
└── scripts/                      # CLI tools
```

## Anti-Patterns Identified

### Critical

- **GOD FILE**: `utils.py` contains ALL base classes, matching logic, tree
  traversal, error handling, and utilities. Must be decomposed.
- **GIANT METHODS IN HOT PATHS**:
  - `BlockBase.match()` — 253 lines mixing comment processing, directive handling, symbol
    table management, label matching, name matching, and scope creation/destruction.
  - `Base.__new__()` — 92 lines of factory + parsing + reader interaction.
  - `BinaryOpBase.match()` — 91 lines of operator matching with branches.
  - `WORDClsBase.match()` — 95 lines with inline regex compilation.

### High

- **GLOBAL MUTABLE STATE**: `SYMBOL_TABLES = SymbolTables()` is a global singleton mutated
  during parsing (`utils.py:74`, used at lines 654, 785, 787, 791, 799). Also `Base.subclasses`
  is a class-level dict populated dynamically at runtime. This makes concurrent parsing
  impossible and testing fragile.
- **CIRCULAR DEPENDENCY HACK**: `DynamicImport` class (`utils.py:306-317`) breaks circular
  imports by monkey-patching class attributes after import time, defeating static analysis.
- **EXCEPTION-DRIVEN CONTROL FLOW**: `NoMatchError` raised/caught as primary backtracking
  mechanism. Python exception handling is expensive in a hot loop. Found in
  `keyword_value_base_classes.py`, `sequence_base_classes.py`, and throughout match methods.

### Medium

- **NO TOKENIZER/LEXER**: Parsing operates directly on strings with `.split()`, `.strip()`,
  `.upper()`, `.replace()` in every match method. `string_replace_map()` protects string
  literals before every expression parse — a workaround for missing lexer stage.
- **NO MEMOIZATION**: Recursive descent retries failed alternatives without caching. Same
  substring parsed repeatedly by different alternatives — exponential worst-case.
- **BOILERPLATE EXPLOSION**: `generated_classes.py` (1013 lines) has 100+ trivially repetitive
  wrapper classes. 13 nearly identical `KeywordValueBase` subclasses in
  `keyword_value_base_classes.py`. Should be metaclass or factory.
- **UNBOUNDED RECURSION**: `_set_parent()` and `walk()` traverse AST with no depth guard.
  Deeply nested Fortran (common in scientific code) risks hitting Python recursion limit (~1000).

### Low

- **UNRESOLVED TECH DEBT**: Multiple `TODO #379` in `stmt_base_classes.py` (lines 2825, 2858,
  2864, 2878) about missing operator import/rename support. `BUG` comment at `utils.py:1600`.
- **WEAK TEST DESIGN**: Monolithic `test_fortran2003.py` (3490 lines). Custom `assert_raises()`
  utility with unclear failure messages. Pattern repeated across 124 test files.

## Rust Migration Plan

### Recommended Stack

| Component        | Crate       | Rationale                                       |
|------------------|-------------|--------------------------------------------------|
| Parser combinator| `winnow`    | Modern nom fork, better errors, streaming support|
| Error reporting  | `miette`    | Span-based diagnostics with source underlines    |
| String interning | `lasso`     | Fast identifier interning, reduces allocations   |
| Python bindings  | `pyo3`      | Seamless Python packaging via maturin            |
| Testing          | `insta`     | Snapshot testing for AST output                  |
| Benchmarking     | `criterion` | Statistical benchmarking for parser performance  |

### Initial Design of Target Module Layout (Rust)

```
src/
├── lib.rs
├── lexer/
│   ├── mod.rs              # Token enum, Span, lexer entry point
│   ├── keywords.rs         # Fortran keyword table (200+ keywords)
│   ├── literals.rs         # Integer, Real, Complex, String, Hollerith
│   ├── operators.rs        # Arithmetic, relational, logical operators
│   ├── preprocessor.rs     # C99 preprocessor directives
│   ├── fixed_form.rs       # Fortran 77 fixed-form column handling
│   └── free_form.rs        # Fortran 90+ free-form with continuations
├── parser/
│   ├── mod.rs
│   ├── expr.rs             # Pratt/precedence-climbing expression parser
│   ├── types.rs            # Type specifications
│   ├── literals.rs         # Literal value parsing
│   ├── names.rs            # Identifiers, keywords
│   ├── arrays.rs           # Array sections, subscripts, coarrays
│   ├── stmts/
│   │   ├── mod.rs          # Statement dispatch
│   │   ├── declarations.rs # Type declarations, IMPLICIT, PARAMETER
│   │   ├── assignments.rs  # Assignment, pointer assignment
│   │   ├── io.rs           # READ, WRITE, OPEN, CLOSE, FORMAT
│   │   ├── control.rs      # IF, DO, SELECT CASE, GOTO, STOP
│   │   ├── allocation.rs   # ALLOCATE, DEALLOCATE
│   │   └── data.rs         # DATA, NAMELIST, EQUIVALENCE, COMMON
│   ├── blocks/
│   │   ├── mod.rs
│   │   ├── if_construct.rs
│   │   ├── do_construct.rs
│   │   ├── select_construct.rs
│   │   ├── where_construct.rs
│   │   ├── forall_construct.rs
│   │   ├── block_construct.rs
│   │   ├── critical_construct.rs
│   │   └── associate_construct.rs
│   └── program/
│       ├── mod.rs
│       ├── program_unit.rs # PROGRAM, MODULE, SUBMODULE, BLOCK DATA
│       ├── subprograms.rs  # SUBROUTINE, FUNCTION
│       ├── interfaces.rs   # INTERFACE blocks
│       ├── use_stmts.rs    # USE, IMPORT
│       └── contains.rs     # CONTAINS section
├── ast/
│   ├── mod.rs
│   ├── nodes.rs            # All AST node types (enums, NOT class hierarchy)
│   ├── visitor.rs          # Visitor trait for AST traversal
│   ├── walker.rs           # Generic tree walker (replaces fparser walk())
│   ├── display.rs          # Fortran source regeneration (replaces tostr())
│   └── span.rs             # Source location tracking
├── semantic/
│   ├── mod.rs
│   ├── symbol_table.rs     # Scoped symbol table (stack-based, NOT global)
│   ├── module_use.rs       # USE statement resolution
│   └── types.rs            # Type representation and checking
├── diagnostics/
│   ├── mod.rs
│   ├── error.rs            # Error types with Span
│   └── report.rs           # Pretty-printing with miette
└── python/
    ├── mod.rs              # PyO3 module definition
    ├── ast_bridge.rs       # Convert Rust AST → Python objects
    └── reader_bridge.rs    # Accept Python file objects
```

### Key Architecture Decisions

1. **Enum-based AST, not class hierarchy**: Rust enums with data replace 200+ Python classes.
   Every node carries a `Span`. Derive `Debug, Clone, PartialEq` on all nodes.
2. **Zero-copy tokenization**: Tokens reference slices of input `&str`. No allocation during lexing.
3. **Result-based backtracking**: `winnow::alt()` returns `Result<T, E>` — replaces Python's
   expensive exception-based `NoMatchError` backtracking at zero cost.
4. **Owned ParseContext**: Symbol table is a struct owned by `ParseContext`, passed through
   parsers. No global state. Thread-safe by construction. Concurrent parsing possible.
5. **Static dispatch**: `winnow::alt()` / Rust `match` arms replace Python's dynamic
   `subclasses` dict lookup for grammar rule dispatch.
6. **Pratt parser for expressions**: Replaces 445 lines of `binary_op_base_classes.py` and
   91-line `BinaryOpBase.match()` with a clean precedence table.

### Anti-Pattern → Rust Solution Mapping

| Python Anti-Pattern                         | Rust Solution                                          |
|---------------------------------------------|--------------------------------------------------------|
| God file (`utils.py`)             | 15+ focused modules under `lexer/`, `parser/`, `ast/`  |
| Giant methods (253-line `BlockBase.match`)   | One function per construct in `blocks/` module          |
| Global `SYMBOL_TABLES` singleton            | `ParseContext` struct, stack-based scope management     |
| `DynamicImport` circular dep hack           | Rust module system with explicit imports                |
| `NoMatchError` exception backtracking       | `winnow::alt()` / `Result<T, ErrMode>` (zero-cost)     |
| String ops as tokenizer (split/strip/upper) | Dedicated `lexer/` module, zero-copy tokens             |
| No memoization (exponential retry)          | Packrat caching via `winnow` or arena-backed memo table |
| 1013-line generated boilerplate classes      | Rust macros / generic types / enum variants             |
| Unbounded `_set_parent()` recursion          | Iterative stack-based traversal in `walker.rs`          |
| Python GC overhead for AST nodes             | Arena allocation (`bumpalo`) or owned enum trees        |

### Phased Execution

```
PARALLEL START:
  Phase 0  [Lexer]                         Weeks 1-3   ← CRITICAL PATH
  Phase 5  [AST types]                     Weeks 1-3
  Phase 7  [Error reporting / diagnostics] Weeks 2-4

SEQUENTIAL (depends on Lexer + AST):
  Phase 1  [Expressions / Pratt parser]    Weeks 3-6
  Phase 2  [Statements]                    Weeks 6-10
  Phase 6  [Symbol table / ParseContext]   Weeks 8-12

SEQUENTIAL (depends on Statements + Symbol table):
  Phase 3  [Block constructs]              Weeks 10-13
  Phase 4  [Program structure / top-level] Weeks 13-16
  Phase 9  [Fortran 2008 extensions]       Weeks 16-18

FINAL:
  Phase 8  [PyO3 Python bindings]          Weeks 18-20
```

### Risk Factors

1. **Fortran grammar is context-sensitive**: `A(I)` could be array access or function call
   depending on declarations. Symbol table must be available DURING parsing, not just after.
2. **Fixed-form Fortran**: Columns 1-6 are labels, column 6 is continuation, columns 7-72 are
   code, spaces are insignificant. Needs dedicated `fixed_form.rs` lexer mode.
3. **Preprocessor**: fparser's `C99Preprocessor.py` is 24K lines. This is a substantial
   sub-parser that must be ported or delegated to an external tool.
4. **Hollerith constants** (e.g., `5Hhello`): Make lexing ambiguous — lexer needs parser
   feedback. Consider a two-pass approach or lexer mode switching.
5. **Backward compatibility**: Existing users depend on Python AST API. PyO3 bindings in
   Phase 8 must mirror the current `fparser.api.parse()` interface.

### Performance Targets

| Metric               | Python (current) | Rust (target) | Improvement |
|----------------------|-----------------|---------------|-------------|
| Parse throughput     | ~1 MB/s         | ~100 MB/s     | 100x        |
| Memory per AST node  | ~400 bytes      | ~64 bytes     | 6x          |
| Startup time         | ~200ms (import) | ~1ms          | 200x        |
| Concurrent parsing   | Impossible      | Safe          | ∞           |

## Build & Test Commands

```bash
# Current Python project
pip install -e ".[dev]"            # Install with dev dependencies
pytest src/fparser/tests/          # Run all tests
pytest src/fparser/two/tests/      # Run Fortran2003/2008 parser tests
python -m fparser src/fparser/tests/fortran2003/  # Parse test files

# Future Rust project (once created)
cargo build --release              # Build optimized binary
cargo test                         # Run all tests
cargo bench                        # Run criterion benchmarks
maturin develop                    # Build + install Python bindings
```
