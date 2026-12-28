import { GrowingText } from './growing-text';
import * as pieces from './pieces';

const EXAMPLES = [
  'a\n10. b\n|-|-|c\n\nd\n\ne',
  '# Title\n\nOne *two* **three** ~~four~~ `five`\n\n```js\na < b\n\n\nc\n```\n\n> six\n\n---\n\nend',
  '3. a\n4. b\n\n5. c\n\n- [x] c\n- [ ] d\n\n| e | f |\n|---|---|\n| g | h |\n\nx\n\ny',
  '- a\n\n  b\n\n- c\n\n    code\n\ntext\n\n1. a\n\n2. b\n\n2\n\n3. c\n\nz\n\nz',
  'a\n\n    code\n\n    more\n\nb\nc\n===\n\nd\n---\n\ne\n\nf',
  '[a]\n\nb\n\nc\n\nd\n\n[a]: https://ok.example\n\n[a]\n\ne',
  'a\n\nb\n\nc\n\n> [a]: https://ok.example\n\n[a] and [b][a]\n\nd',
  'a [1:]: b\n\n[x]: javascript:alert(1)\n\n[x]\n\nc\n\nd',
  '<div>\n\n<!-- a\n\nb\n\nc --> d\n\n<script>\n\nx\n\n</script>\n\ne\n\nf',
  'a\r\n\r\nb\r\rc\r\n\r\n- d\r\n\r\ne\r\n\r\nf',
  '~~~\na\n\nb\n\nc\n\nd\n~~~~\n\ne\n\n````\n```\n\n```\n````\n\nf\n\ng',
  '\n\n\n  a\n\n \t \n\nb\n\n***\n\n***\n\n***\n\n&lt;c',
  '| a |\n|---|\n| b |\nc\n\n| d |\n\n|---|\n\ne\n\n> a\nb\n\n> c\n\nd\n\nf',
];

describe('GrowingText', () => {
  afterEach(() => vi.restoreAllMocks());

  it.each(EXAMPLES)('gives the same result as reading it whole: %j', (example) => {
    for (const size of [1, 3, 7]) {
      const growing = new GrowingText();
      for (let end = 0; end < example.length; end += size) {
        const blocks = growing.append(example.slice(end, end + size));
        const until = example.slice(0, end + size).replace(/\r$/, '');
        expect(blocks.flat()).toEqual(pieces.toPieces(until));
      }
    }
  });

  it('does not read finished blocks again', () => {
    const growing = new GrowingText();
    const read = vi.spyOn(pieces.reader, 'blocks');
    const paragraph = 'Some words. '.repeat(20) + '\n\n';
    let before = growing.append(paragraph.repeat(10));
    for (let i = 0; i < 100; i++) {
      const blocks = growing.append(paragraph);
      expect(blocks.length).toBe(11 + i);
      // The same object, so that nothing is drawn again.
      expect(blocks[7 + i]).toBe(before[7 + i]);
      before = blocks;
    }
    const lengths = read.mock.calls.slice(1).map(([text]) => text.length);
    expect(Math.max(...lengths)).toBeLessThanOrEqual(3 * paragraph.length);
  });

  it('a link defined later changes nothing that was hidden', () => {
    const growing = new GrowingText();
    const text = '[a]\n\nb\n\nc\n\nd\n\n';
    growing.append(text);
    const blocks = growing.append('[a]: javascript:alert(1)\n\n');
    expect(JSON.stringify(blocks)).not.toContain('"link"');
    expect(JSON.stringify(blocks)).toContain('javascript:alert(1)');
  });

  it('keeps the limits of the whole text', () => {
    for (const block of ['*a* '.repeat(1000) + '\n\n', 'a'.repeat(60_000) + '\n\n']) {
      const growing = new GrowingText();
      let blocks: readonly pieces.Piece[][] = [];
      for (let i = 0; i < 25; i++) blocks = growing.append(block);
      expect(blocks).toEqual([[{ kind: 'text', text: block.repeat(25) }]]);
      expect(growing.append('b').flat()).toEqual([{ kind: 'text', text: block.repeat(25) + 'b' }]);
    }
  });

  it('stops reading what is too complex', () => {
    const growing = new GrowingText();
    growing.append('> '.repeat(21) + 'a');
    const read = vi.spyOn(pieces.reader, 'blocks');
    growing.append('b');
    expect(read).not.toHaveBeenCalled();
  });
});
