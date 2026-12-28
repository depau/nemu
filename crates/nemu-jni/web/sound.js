// Plays the ring of src/web_player.rs.

registerProcessor("nemu", class extends AudioWorkletProcessor {
  constructor({ processorOptions: { buffer, ring } }) {
    super();
    this.counts = new Int32Array(buffer, ring, 2);
    this.samples = new Int16Array(buffer, ring + 8, 16384);
  }

  process(_, [[left, right]]) {
    const [counts, samples] = [this.counts, this.samples];
    let at = counts[1];
    const there = Math.min(Atomics.load(counts, 0) - at | 0, left.length);
    for (let i = 0; i < there; i++, at = at + 1 | 0) {
      left[i] = samples[(2 * at) & 16383] / 32768;
      right[i] = samples[(2 * at + 1) & 16383] / 32768;
    }
    Atomics.store(counts, 1, at);
    return true;
  }
});
