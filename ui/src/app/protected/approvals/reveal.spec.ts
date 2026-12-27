import { reveal } from './reveal';

const shown = (text: string) =>
  reveal(text)
    .map((part) => (part.code ? `[${part.text}]` : part.text))
    .join('');

describe('reveal', () => {
  it('keeps normal text, line breaks and tabs', () => {
    const text = 'Año ñandú\n\t{"a": "日本 😀"}';
    expect(reveal(text)).toEqual([{ text, code: false }]);
    expect(reveal('')).toEqual([]);
  });

  it.each([
    ['a\u202Eb', 'a[U+202E]b'],
    ['a\u200Bb', 'a[U+200B]b'],
    ['a\u2066\u2069b', 'a[U+2066][U+2069]b'],
    ['\uFEFFa', '[U+FEFF]a'],
    ['a\u00A0b', 'a[U+00A0]b'],
    ['a\u3164b', 'a[U+3164]b'],
    ['a\u2028b', 'a[U+2028]b'],
    ['a\rb\u0000\u001B', 'a[U+000D]b[U+0000][U+001B]'],
    ['a\u{E0041}b', 'a[U+E0041]b'],
    ['a\uFE0Fb', 'a[U+FE0F]b'],
    ['a\uD800b', 'a[U+D800]b'],
  ])('shows what hides in %j', (text, expected) => {
    expect(shown(text)).toBe(expected);
  });
});
