import { reveal } from './reveal';

const shown = (text: string, oneLine = false) =>
  reveal(text, oneLine)
    .map((part) => (part.code ? `[${part.text}]` : part.text))
    .join('');

describe('reveal', () => {
  it('keeps normal text, line breaks and tabs', () => {
    const text = 'Año ñandú\n\t{"a": "日本 😀"}';
    expect(reveal(text)).toEqual([{ text, code: false }]);
    expect(reveal('')).toEqual([]);
  });

  it('shows line breaks and tabs as codes in a single line', () => {
    expect(shown('a\n\tb', true)).toBe('a[U+000A][U+0009]b');
  });

  it('keeps accents, but not marks that cover other text', () => {
    expect(shown('n\u0303o a\u0302\u0301')).toBe('n\u0303o a\u0302\u0301');
    expect(shown('a\u0302\u0301\u0300\u0300b')).toBe('a\u0302\u0301[U+0300][U+0300]b');
    expect(shown('a\u0338b\u20DD')).toBe('a[U+0338]b[U+20DD]');
    expect(shown('\u0301a')).toBe('[U+0301]a');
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
