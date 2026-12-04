# Why labelling is the work

A speech model only gets better when training can see what is wrong with what it said. The rendering pipeline runs through many components and passes, so understanding it takes instruments. This is where ggtts comes in, it provides named hooks to measure and to experiment. Along that line, human feedback is one of the most valuable instruments, and a major focus for ggtts.

![Renders are plentiful, labels are the bottleneck, better training follows](images/why-labels.svg)

Labels are the bottleneck, so ggtts exists to make labelling easy and fun. Render fast, listen anywhere, mark in one tap, and every mark lands in one shared store. The marks then go back into training, as better training data and as pairs of a wrong reading against a right one that teach the model to prefer the right one.

The loop that carries a mark from a listen into training is in [labelling-loop.md](labelling-loop.md).
