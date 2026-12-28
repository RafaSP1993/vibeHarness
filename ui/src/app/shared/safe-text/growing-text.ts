import { MAX_LENGTH, MAX_LIST_COST, MAX_PIECES, Piece, listCost, reader } from './pieces';

/** The start of a line that could define a link, also for the text before it. */
const DEFINITION = /^[ \t>*+\-\d.)]*\[(?:[^[\]\\]|\\[^])+\]:/m;

/**
 * Reads Markdown that grows. It reads again only its last blocks, and the finished ones keep the
 * same object. The result is always the one of reading the whole text.
 */
export class GrowingText {
  private text = '';
  /** What is after the finished blocks. */
  private tail = '';
  private readonly finished: Piece[][] = [];
  private count = 1;
  private cost = 0;
  /** With a definition, nothing is finished until the end. */
  private defines = false;
  private tooComplex = false;

  append(more: string): readonly Piece[][] {
    // The other half of a line end can still come.
    const before = this.text.endsWith('\r') ? '\r' : '';
    this.text += more;
    this.tail += (before + more).replace(/\r$/, '').replace(/\r\n?/g, '\n');
    if (!this.defines && DEFINITION.test(this.tail)) {
      this.defines = true;
      this.tail = this.text.replace(/\r$/, '').replace(/\r\n?/g, '\n');
      this.finished.length = 0;
      this.count = 1;
      this.cost = 0;
    }
    return this.read() ?? [[{ kind: 'text', text: this.text }]];
  }

  private read(): Piece[][] | null {
    if (this.tooComplex) return null;
    const cost = this.cost + listCost(this.tail);
    const fits = this.text.length <= MAX_LENGTH && cost <= MAX_LIST_COST;
    const blocks = fits ? reader.blocks(this.tail) : null;
    const count = blocks?.reduce((all, block) => all + block.count, this.count) ?? 0;
    if (!blocks || count > MAX_PIECES) {
      this.tooComplex = true;
      return null;
    }
    const open = this.defines ? 0 : firstOpen(blocks);
    const ended = blocks.slice(0, open);
    const raw = ended.map((block) => block.raw).join('');
    // A reader that changes the text cannot say where to cut it.
    if (raw && this.tail.startsWith(raw)) {
      for (const block of ended) {
        if (block.pieces.length) this.finished.push(block.pieces);
        this.count += block.count;
      }
      this.cost += listCost(raw);
      this.tail = this.tail.slice(raw.length);
      return [...this.finished, ...shown(blocks.slice(open))];
    }
    return [...this.finished, ...shown(blocks)];
  }
}

function shown(blocks: { pieces: Piece[] }[]): Piece[][] {
  return blocks.map((block) => block.pieces).filter((pieces) => pieces.length);
}

/**
 * The first block that can still change. The last one can, and also the one before: the last can
 * be the start of a line that goes on with it, such as the `2` of `2. b`. Without an empty line
 * between two blocks, the next lines can also join them.
 */
function firstOpen(blocks: { type: string; raw: string }[]): number {
  let left = 2;
  for (let i = blocks.length - 1; i > 0; i--) {
    if (blocks[i].type !== 'space') left--;
    if (left <= 0 && /\n[ \t]*\n$/.test(blocks[i - 1].raw)) return i;
  }
  return 0;
}
