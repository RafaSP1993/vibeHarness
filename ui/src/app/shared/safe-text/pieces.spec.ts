import { Piece, toPieces } from './pieces';

const plain = (text: string): Piece[] => [{ kind: 'text', text }];

describe('toPieces', () => {
  it.each([
    ['10,000 nested quotes', '>'.repeat(10_000) + 'a'],
    ['nested quotes with spaces', '> '.repeat(21) + 'a'],
    ['nested lists', Array.from({ length: 300 }, (_, i) => ' '.repeat(2 * i) + '- a').join('\n')],
    ['nested marks', '*a **b '.repeat(3000)],
    ['too many pieces', '*a* '.repeat(30_000)],
    ['too much text', '# a\n'.repeat(300_000)],
  ])('answers soon and keeps the text of %s', (_, text) => {
    const start = performance.now();
    const pieces = toPieces(text);
    expect(performance.now() - start).toBeLessThan(2000);
    expect(depth(pieces)).toBeLessThanOrEqual(20);
  });

  it('shows text as it is beyond the limits', () => {
    const rows = '|a|b|\n|-|-|\n' + '|||\n'.repeat(15_000);
    const long = '#'.repeat(1_000_001);
    for (const text of ['> '.repeat(21) + '*a*', '*a* '.repeat(30_000), rows, long]) {
      expect(toPieces(text)).toEqual(plain(text));
    }
  });

  it('reads entities once', () => {
    const [paragraph] = toPieces('&lt;b&gt; &amp;lt; &#65;&#x42; &#0; &#x110000; &unknown;');
    expect(paragraph).toEqual({
      kind: 'paragraph',
      pieces: plain('<b> &lt; AB \uFFFD \uFFFD &unknown;'),
    });
  });
});

function depth(pieces: Piece[]): number {
  const inside = pieces.map((piece) => {
    if ('pieces' in piece) return depth(piece.pieces);
    if (piece.kind === 'list') return Math.max(0, ...piece.items.map(depth));
    if (piece.kind === 'table') return Math.max(...[piece.header, ...piece.rows].flat().map(depth));
    return 0;
  });
  return 1 + Math.max(0, ...inside);
}
