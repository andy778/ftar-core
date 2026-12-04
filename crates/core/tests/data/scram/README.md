# SCRAM's benchmark fault trees

Fault trees in the Open-PSA Model Exchange Format (MEF), copied unchanged from
[SCRAM](https://github.com/rakhimov/scram) `input/` at commit
`b85b78940de38996eeffec54d946824bd4280a1c` (2019-07-03). SCRAM is distributed under the GNU General
Public License version 3 or later. The Chinese and Baobab trees are from Antoine Rauzy's Aralia
benchmark set; Theatre, Lift and Three Motor are OpenFTA's examples.

`crates/core/tests/scram_benchmarks.rs` converts them to ftar's text format and checks ftar's results
against the values SCRAM's own tests expect (`tests/bench_*_tests.cc` at the same commit). See
`docs/VERIFICATION.md`.
