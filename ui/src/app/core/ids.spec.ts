import { newId } from './ids';

describe('newId', () => {
  it('writes the time first, and the version that the core accepts', () => {
    const id = newId(0x0123_4567_89ab);
    expect(id).toMatch(/^01234567-89ab-7[\da-f]{3}-[89ab][\da-f]{3}-[\da-f]{12}$/);
    expect(newId(1)).not.toBe(newId(1));
  });
});
