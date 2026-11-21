# Learning: models that learn from the plant (design, owner 2026-11-20)

Status: design, parked behind the core split and the CLR fix. Screens: docs/designs/v27/learning.html
and teach.html.

## Why
Data that nobody uses is storage cost. Learning turns readings plus the plant's own answers
(Decisions, work orders, lab results, prices) into facts rules and people use: an anomaly, a
forecast, a cost, a failure warning. "Learning" is the word on screen; "model" stays the plant
model (one word per concept).

## Kinds (open list: each comes as a learning pack, none hard-coded)
| Kind | Answers | Learns from | How |
|---|---|---|---|
| Anomaly | is this normal? | the machine's own history | unsupervised |
| Forecast | what will this be later? | the value's history | self-supervised (the answer arrives later) |
| Soft sensor | what would a sensor read here? | periods with a real meter | supervised |
| Failure ahead | when will it fail? | history + work orders / tickets | supervised |
| Classification | which one is it? (names, fault cause) | Decisions answers | supervised |
| Batch quality | will this batch be in spec? | past batches + lab results | supervised |
| Cost and energy | what does it cost? | readings + ERP prices / tariffs | supervised |
| Optimisation | what setting is best? | settings vs outcome | advice only, never writes |
| Cross-site | does site A warn about B? | both sites on Nexo | supervised or self-supervised |
Reinforcement learning (trial on the plant) is not used.

The loop: a plant starts unsupervised (nothing is labelled); normal work (Decisions, work orders,
lab results) produces answers; supervised versions grow from them; every version is scored on the
answers so far before approval.

## Shape
```
┌─────────────────────────────────────────────────────────┐
│ LEARNING PACK (data)  inputs in ontology words · target │
│  (where answers come from, or none) · trainer · check   │
├─────────────────────────────────────────────────────────┤
│ DATASET BUILDER  read side over the sealed log (as the  │
│  naming profiler) · readings by ontology path · labels  │
│  from Decisions, work orders, lab results · leaves out  │
│  gaps, maintenance, held batches                        │
├─────────────────────────────────────────────────────────┤
│ TRAINERS  port: fit(dataset) -> model file              │
│  built in (Rust, CPU): normal behaviour, trees,         │
│  smoothing, regression · packages in any language via   │
│  the process pipe · external ML platform via an adapter │
├─────────────────────────────────────────────────────────┤
│ EVALUATION  held-back history + answers -> a version    │
│  that waits in Decisions                                │
├─────────────────────────────────────────────────────────┤
│ RUNTIME  every model is ONNX -> one runner on edge or   │
│  Nexo · output = an ontology fact sealed in the log     │
└─────────────────────────────────────────────────────────┘
```
- Packs speak ontology words, not tags, so one pack works at every site.
- One runtime: every trainer emits ONNX; built-in, package and bring-your-own models run the same.
- Trainers are packages behind a port, like adapters; nothing new in the core.
- Model versions are a record kind owned by the learning crate (open records, core split).
- Learning is its own role crate (lean core); a collect-only edge does not carry it.
- Ways in (teach.html): Ask (Kyubi proposes the setup as cards), templates, learning packs, bring
  your own (ONNX file, ML platform adapter). All end in the same cards, scored, approved in
  Decisions.

## Compute
Plant data is small tables of numbers (7 signals x 1/s x 14 days ~ 8.5 M numbers ~ 70 MB). The
everyday kinds train on a CPU in seconds to minutes (edge or Nexo); a Pi can retrain a small
anomaly model overnight. GPUs only for images, video and language; those stay outside Kyubi (the
customer's platform, a cloud GPU, Claude for Ask), Kyubi sends named data and runs the result.
Camera vision at the edge would want a box like the Jetson.

## Never
A model never writes to the plant, changes a rule, or runs unapproved. Training data leaves a
site only with that site's consent.

## Build order (when it is its turn)
1. Dataset builder + anomaly trainer (no answers needed), on the naming profiler.
2. ONNX runtime on the edge.
3. Labels from Decisions and work orders; trees trainer.
4. Packs, templates, Ask.
5. Bring your own.

## Check before any brief
ONNX Runtime and the tree library: licence, size on a Pi, build on Windows / Linux / ARM.
Training time on a Pi vs Nexo, measured. The answer-key format shared with naming.
