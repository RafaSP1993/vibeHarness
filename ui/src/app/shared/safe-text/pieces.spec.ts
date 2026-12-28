import { Piece, toPieces } from './pieces';

const plain = (text: string): Piece[] => [{ kind: 'text', text }];

describe('toPieces', () => {
  it.each([
    ['10,000 nested quotes', '>'.repeat(10_000) + 'a'],
    ['nested quotes with spaces', '> '.repeat(21) + 'a'],
    ['nested lists', Array.from({ length: 300 }, (_, i) => ' '.repeat(2 * i) + '- a').join('\n')],
    ['nested marks', '*a **b '.repeat(3000)],
    ['too many pieces', '*a* '.repeat(30_000)],
    ['one line of quotes', '>'.repeat(990_000)],
    ['a list item with many lines', '- a\n' + '  b\n'.repeat(200_000)],
    ['a list item that goes on', '- a\n' + 'b\n'.repeat(200_000)],
    ['a list item with long lines', '- a\n' + `  ${'b'.repeat(60)}\n`.repeat(15_000)],
    ['a quote with many lines', '> a\n'.repeat(200_000)],
    ['a list item with empty lines', '- a\n' + '\n  b\n'.repeat(150_000)],
    ['many short items', '- a\n'.repeat(200_000)],
    ['several long items', ('- a\n' + '  b\n'.repeat(2500) + '\nx\n\n').repeat(60)],
    ['nested marks together', '*a **b'.repeat(20_000)],
    ['lines that only look empty', '- a\n' + '  b\n\f\n'.repeat(15_000)],
    ['lines with a hard space', '- a\n' + '  b\n\u00A0\n'.repeat(15_000)],
    ['old line ends', '- a\r' + '  b\r'.repeat(200_000)],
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
    for (const text of [
      '> '.repeat(21) + '*a*',
      '*a **b'.repeat(100_000),
      '*a* '.repeat(30_000),
      rows,
      long,
    ]) {
      expect(toPieces(text)).toEqual(plain(text));
    }
  });

  it('reads long answers', () => {
    const answer = ('## Title\n\n' + 'Some words. '.repeat(40) + '\n\n- one\n- two\n\n').repeat(
      300,
    );
    expect(toPieces(answer).length).toBe(900);
    const [code] = toPieces('```\n' + '  line of code\n'.repeat(2000) + '```');
    expect(code.kind).toBe('codeblock');
    const [drawing] = toPieces('```\n' + ' '.repeat(100) + '- a\n```');
    expect(drawing.kind).toBe('codeblock');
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
