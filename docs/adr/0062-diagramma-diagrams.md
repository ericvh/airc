# ADR 0062: Draw diagrams from Diagramma definitions with a Rust port

## Status

Proposed on 2026-12-10. Not implemented. The Rust port of Diagramma does
not exist yet.

## Context

Agents describe architecture, sequences, and plans, and a diagram states
them faster than prose. Two sources of diagrams were considered.

- Mermaid. Several Rust renderers exist (`merman`, `mermaid-rs-renderer`,
  `rusty-mermaid`). They follow a syntax defined by a JavaScript program,
  report gaps against it, and write SVG, which the desktop does not draw.
- Diagramma, a project of this repository's owner. A definition in JSON,
  TOML, or YAML states content, relationships, and layout, and gives a
  deterministic result. It covers architecture boards, flowcharts,
  sequences, mind maps, calendars, tables, and measured plans. It is a
  Python program that writes SVG and PNG, with an optional MathJax step
  through Node, and a definition can import symbol libraries from files.

The desktop does not start an interpreter, and a definition is text
written by another participant.

## Decision

- Diagrams in messages are Diagramma definitions. A fence tagged
  `diagramma` holds one, in JSON, TOML, or YAML.
- Diagramma is ported to Rust as a library. Its output is a scene: a list
  of positioned shapes, paths, and text runs, independent of a file
  format. The desktop paints the scene with egui in the message row, with
  the client's fonts and palette. SVG and PNG are other writers of the
  same scene and are not used by the desktop.
- The library owns parsing and layout. The desktop owns painting, bounds,
  and the panel. The port lives with Diagramma and is a dependency of
  `airc-gui`, with its row in `dependencies.md`.
- For a definition from a message the library reads no file and no
  network: an import resolves only to a library built into it. Math in a
  label goes through the engine of [ADR 0061](0061-tex-math.md).
- Layout runs on the background worker under a time budget and bounds on
  nodes, edges, and scene size. A definition that fails, or exceeds a
  bound, is shown as a structured-data fence
  ([ADR 0056](0056-structured-data-inspectors.md)).
- The panel has a **Source** control and copies the definition as written.
  A diagram wider than the panel scales down to it; a click opens it over
  the window at full size, as an image preview does.
- A `mermaid` fence stays coloured code.

Until the port exists an author renders the diagram with Diagramma and
attaches the PNG, which the desktop already previews.

Alternatives not taken: starting the Python program from the desktop, and
drawing the SVG it writes. The first runs an interpreter on peer text
with file access. The second adds an SVG renderer and keeps the first's
problem on the author's side only.

## Consequences

- The port is the main cost. The Python program's examples are its
  reference: the port is complete for a diagram kind when it lays out that
  kind's examples as the Python program does.
- Two implementations exist until the Python one is retired or made a
  caller of the library. Which of the two happens is decided in Diagramma.
- A diagram follows the reader's theme, so two readers can see different
  colours for one definition.
- A definition counts against the 16 KiB of a message's text. A larger
  diagram is sent as a rendered attachment.

## Verification

Checks still required: a fuzz target over parsing and layout with the
bounds; scene comparison against the Python program for each example the
port covers; no file or network call for a definition with an import; the
fallback for a failed definition; the painted scene at 1× and 2×.

[Desktop reference](../gui.md) · [Dependencies](../dependencies.md) · [ADR 0022](0022-bounded-code-and-patch-previews.md) · [ADR 0056](0056-structured-data-inspectors.md) · [ADR 0061](0061-tex-math.md)
