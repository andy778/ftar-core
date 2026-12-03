# From a system description to numbers, with an AI

An AI agent can write a fault tree from a description of a system (or from its code), and ftar can
calculate it. This is one small example.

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

## Doing it with an agent

Register the [MCP server](mcp.md), give the agent the description or point it at the code, and ask for
a fault tree for one named top event. It can build the tree with `tree_new`, `tree_edit` and
`event_set`, or write a `.ftt` file and open it with `tree_open`, then run `analysis_cutsets` and
`analysis_probability`. Ask it to list its assumptions, and review them.
