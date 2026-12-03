# From a system description to numbers, with an AI

An AI agent can write a fault tree from a description of a system (or from its code), and ftar can
calculate it. This is one small system, worked both ways.

## The description

> A basement has a sump with two pumps. The main pump runs from mains power and is started by a float
> switch. A backup pump runs from a battery and has its own float switch. Both pumps push water out
> through one shared discharge pipe. What can flood the basement during a storm?

## The tree

An AI wrote [examples/sump-pump.ftt](examples/sump-pump.ftt) from that text, in the
[text format](TEXT-FORMAT.md). **The probabilities are made up for illustration.** The description
gives none.

## The numbers

```sh
ftar cutsets docs/examples/sump-pump.ftt
ftar prob docs/examples/sump-pump.ftt
```

- 10 minimal cut sets: the blocked pipe alone, and each of 3 main-side failures paired with each of
  3 backup-side failures.
- Top event probability per storm: 0.016256.
- The largest cut sets are the blocked pipe, and mains loss with a flat battery (0.005 each).

## What a person still has to check

- **The numbers.** Replace them with data for the real parts.
- **Dependencies.** A long power cut can also be why the battery is flat. The tree treats the two as
  independent, so it probably understates the risk.
- **Missing causes.** The description says nothing about inflow beyond pump capacity, or about
  maintenance mistakes, so the tree has neither.

## From the code instead

A description says what a system is meant to do. Its code says what it does. Here an agent was given
the sump's controller firmware, [examples/sump-controller.rs](examples/sump-controller.rs), and
asked for a tree for the same top event. It built the tree through the [MCP server](mcp.md), one
tool call at a time, and saved it as [examples/sump-from-code.ftt](examples/sump-from-code.ftt). The
calls it made are in [examples/sump-from-code.json](examples/sump-from-code.json). Replay them with:

```sh
cd docs/examples && ftar run sump-from-code.json
```

The code disagrees with the description in two places, and the tree follows the code:

- **One level sensor, not two float switches.** `tick` starts both pumps from `level_mm()`, so a
  sensor that reads low stops both. So does a stopped controller board.
- **The backup checks the relay, not the pump.** It runs only while `main_relay()` is off. If the
  main pump motor fails while mains is up, the relay stays on and the backup never starts. A main
  pump failure on its own floods the basement. The backup covers only a mains failure.

With the same made-up probabilities, plus 0.01 for the sensor and 0.002 for the controller:

- 6 minimal cut sets: 4 single events (blocked pipe, level sensor, controller, main pump) and mains
  loss paired with each of 2 backup failures.
- Top event probability per storm: 0.043229, about 2.7 times the 0.016256 from the description.
- The main pump on its own is the largest cut set (0.02, 46% importance). Starting the backup on a
  high level, or checking motor current or flow, would remove it.

To see both trees side by side, run `docs/examples/sump-demo.sh` (bash). It steps through the code,
replays the agent's calls, analyses both trees and opens the code-derived one in the GUI. Pass
`--batch` for no pauses and no GUI.

The same checks apply as above. Reading the code also adds one: **the code may not be what is
deployed.** Name the version the tree was built from.

## Doing it with an agent

Register the [MCP server](mcp.md), give the agent the description or point it at the code, and ask for
a fault tree for one named top event. It can build the tree with `tree_new`, `tree_edit` and
`event_set`, or write a `.ftt` file and open it with `tree_open`, then run `analysis_cutsets` and
`analysis_probability`. Ask it to list its assumptions and where the code and the description
disagree, and review them.
