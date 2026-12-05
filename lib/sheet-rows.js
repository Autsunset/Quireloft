export const blockRows = 32
export const maxRows = 1048576
const maxBlocks = maxRows / blockRows
const estimatedHeight = 28 * blockRows

// Sparse prefix sums keep measured blocks usable after their DOM rows are recycled.
export class SheetRows {
  heights = new Map()
  deltas = new Map()

  measure(block, height) {
    const change = height - this.height(block)
    if (Math.abs(change) < 0.01) return
    this.heights.set(block, height)
    for (let i = block + 1; i <= maxBlocks; i += i & -i)
      this.deltas.set(i, (this.deltas.get(i) ?? 0) + change)
  }

  height(block) { return this.heights.get(block) ?? estimatedHeight }

  offset(block) {
    let y = block * estimatedHeight
    for (let i = block; i > 0; i -= i & -i) y += this.deltas.get(i) ?? 0
    return y
  }

  blockAt(y, blocks) {
    let low = 0, high = blocks
    while (low + 1 < high) {
      const middle = (low + high) >> 1
      if (this.offset(middle) <= y) low = middle
      else high = middle
    }
    return low
  }
}
