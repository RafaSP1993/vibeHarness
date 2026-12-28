import { toDollars, toMicros } from './money';

describe('money', () => {
  it.each([
    [0, '0,00'],
    [1_000_000, '1,00'],
    [250_000, '0,25'],
    [1_234_567, '1,234567'],
    [10_000_000_000, '10000,00'],
    [100, '0,0001'],
  ])('writes %i as %s and reads it back', (micros, text) => {
    expect(toDollars(micros)).toBe(text);
    expect(toMicros(text)).toBe(micros);
  });

  it.each([
    ['5', 5_000_000],
    [' 1,5 ', 1_500_000],
    ['0,000001', 1],
  ])('reads "%s"', (text, micros) => {
    expect(toMicros(text)).toBe(micros);
  });

  it.each(['', '1.5', '1.000', '-1', '1,', ',5', '1,0000001', '1e3', '123456', 'uno'])(
    'refuses "%s"',
    (text) => {
      expect(toMicros(text)).toBeNull();
    },
  );
});
