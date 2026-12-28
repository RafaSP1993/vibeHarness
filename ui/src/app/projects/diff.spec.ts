import { diff } from './diff';

const short = (before: string, after: string) =>
  diff(before, after).map(
    (line) => ({ same: ' ', added: '+', removed: '-' })[line.kind] + line.text,
  );

describe('diff', () => {
  it.each([
    ['a\nb', 'a\nb', [' a', ' b']],
    ['a\nb\nc', 'a\nx\nc', [' a', '-b', '+x', ' c']],
    ['a\nb\nc\nd', 'b\nd\ne', ['-a', ' b', '-c', ' d', '+e']],
    ['', 'a', ['+a']],
    ['a', '', ['-a']],
    ['', '', []],
  ])('of %j and %j', (before, after, lines) => {
    expect(short(before, after)).toEqual(lines);
  });

  it('is quick with thousands of lines', () => {
    const many = (letter: string) => Array.from({ length: 8000 }, (_, i) => letter + i).join('\n');
    const lines = diff(many('a'), many('b'));
    expect(lines.length).toBe(16_000);
    expect(lines[0].kind).toBe('removed');
  });
});
