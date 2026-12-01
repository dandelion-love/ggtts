# The labelling loop

![The loop: render, listen, mark, store, feed back](images/loop.svg)

1. **Render.** Text or a book chapter into speech, with a fixed seed so the render can be reproduced exactly.
2. **Listen.** On desktop or on a phone.
3. **Mark.** Say what is wrong and where: a wrong tone, a wrong reading, a skipped word. This is the human-feedback instrument: one tap per mark, where you are listening.
4. **Store.** Every instrument reading for a clip lands in one record. See [instruments.md](instruments.md) for what a record holds.
5. **Feed back.** Marks go back into training: better training data, and pairs of a wrong reading against a right one that teach the model to prefer the right one.

Render a story and listen while it renders:

```bash
ggtts-render --story story.txt --out story.flac --stream - --stream-format wav | ffplay -nodisp -autoexit -i -
```

Why the loop exists is in [why-labelling.md](why-labelling.md). The instruments it runs on are in [instruments.md](instruments.md).
