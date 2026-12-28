import { TestBed } from '@angular/core/testing';
import type { Message } from '../../generated/Message';
import { render } from '../../testing';
import { question, reply } from '../testing';
import { toTurns } from '../turns';
import { TurnComponent } from '../turn/turn.component';
import { quoteOf } from './quote';

const SAMPLE = [
  'Aquí tienes **tres ideas** 👍:',
  '',
  '1. Un _estribillo_ corto',
  '2. Otra idea, `la la`',
  '   - dentro, 2. Otra',
  '',
  '## Más *cosas*',
  '',
  'Mira [esta web](https://example.com/idea) y vuelve &amp; sigue. ¿Otra idea? «Sí».',
  'Segunda línea.',
  '',
  '| a | b |',
  '|---|---|',
  '| uno | **dos** |',
  '',
  '```js',
  'const idea = [1](2);',
  '```',
  '',
  'Final.',
].join('\n');

describe('quoteOf', () => {
  let page: HTMLElement;
  let messages: Message[];
  const show = async (...shown: Message[]) => {
    messages = shown;
    ({ page } = await render(TurnComponent, {}, undefined, {
      inputs: { turn: toTurns(shown, null)[0] },
    }));
  };
  const find = (id: string) => messages.find((one) => one.id === id);
  /** All the shown text of the reply, with the place of each character. */
  const letters = () => {
    const walker = document.createTreeWalker(page, NodeFilter.SHOW_TEXT);
    const found: { node: Text; offset: number; letter: string }[] = [];
    while (walker.nextNode()) {
      const node = walker.currentNode as Text;
      if (!node.parentElement?.closest('[data-part]')) continue;
      [...node.data].forEach((letter, i) => {
        found.push({ node, offset: [...node.data].slice(0, i).join('').length, letter });
      });
    }
    return found;
  };
  const select = (text: string, until = text) => {
    const all = letters();
    const shown = all.map((one) => one.letter);
    const at = (words: string, from = 0) => {
      const wanted = [...words];
      for (let i = from; i < shown.length; i++) {
        if (wanted.every((letter, j) => shown[i + j] === letter)) return i;
      }
      throw new Error(`no "${words}"`);
    };
    const start = at(text);
    const end = at(until, start) + [...until].length - 1;
    const range = document.createRange();
    range.setStart(all[start].node, all[start].offset);
    range.setEnd(all[end].node, all[end].offset + all[end].letter.length);
    return quoteOf(range, find);
  };
  const cut = (text: string, place: { start: number; end: number } | undefined) =>
    place && [...text].slice(place.start, place.end).join('');

  it.each([
    ['tres', 'tres', 'tres'],
    ['tienes', 'tres', 'tienes **tres'],
    ['tres', '👍:', 'tres ideas** 👍:'],
    ['estribillo', 'corto', 'estribillo_ corto'],
    ['Otra idea', 'Otra idea', 'Otra idea'],
    ['corto', 'Otra idea', 'corto\n2. Otra idea'],
    ['dentro', '2. Otra', 'dentro, 2. Otra'],
    ['Más', 'cosas', 'Más *cosas'],
    ['esta web', 'esta web', 'esta web'],
    ['¿Otra', '«Sí».', '¿Otra idea? «Sí».'],
    ['uno', 'dos', 'uno | **dos'],
    ['const', '];', undefined],
    ['Final.', 'Final.', 'Final.'],
  ])('finds from %j to %j', async (from, until, expected) => {
    await show(question('t', 'Hola'), reply('t', SAMPLE));
    const place = select(from, until.trim() === '];' ? '(2);' : until);
    expect(place?.place.message_id).toBe('t-reply');
    expect(cut(SAMPLE, place?.place)).toBe(expected ?? 'const idea = [1](2);');
    expect(place?.text).toBe(expected ?? 'const idea = [1](2);');
  });

  it('takes the whole block if it cannot know the place', async () => {
    const text = 'One.\n\nA &lt;b&gt; c\n\nEnd.';
    await show(question('t', 'Hola'), reply('t', text));
    expect(cut(text, select('A <b', '> c')?.place)).toBe('A &lt;b&gt; c');
  });

  it('crosses blocks', async () => {
    await show(question('t', 'Hola'), reply('t', SAMPLE));
    const quoted = cut(SAMPLE, select('ideas', 'cosas')?.place) ?? '';
    expect(SAMPLE).toContain(quoted);
    expect([quoted.startsWith('ideas** 👍'), quoted.endsWith('Más *cosas')]).toEqual([true, true]);
  });

  it('never quotes other words than the selected ones', async () => {
    await show(question('t', 'Hola'), reply('t', SAMPLE));
    const words = (text: string) => text.match(/[\p{L}\p{N}]+/gu) ?? [];
    const all = letters().filter((one) => one.node.parentElement?.closest('.reply'));
    for (let i = 0; i < all.length; i += 7) {
      for (const length of [1, 9, 40]) {
        const last = Math.min(i + length, all.length) - 1;
        const range = document.createRange();
        range.setStart(all[i].node, all[i].offset);
        range.setEnd(all[last].node, all[last].offset + all[last].letter.length);
        const place = quoteOf(range, find)?.place;
        const chosen = all.slice(i, last + 1);
        // Two items of a list have nothing between them on the screen.
        const text = chosen.map((one, j) =>
          one.node === chosen[j + 1]?.node ? one.letter : `${one.letter} `,
        );
        const selected = words(text.join(''));
        const quoted = words(cut(SAMPLE, place) ?? '').join(' ');
        for (const word of selected) {
          // The host after a link is not in the text, and an entity has another name.
          if (!'example.com'.includes(word)) expect(quoted).toContain(word);
        }
      }
    }
  });

  it('quotes a question as it was written, and only its own text', async () => {
    const asked = question('t', 'uno **dos** 👍 tres');
    asked.parts.unshift({
      kind: 'quote',
      text: 'Not this',
      source: { message_id: 'x', author: 'model' },
    });
    await show(asked, reply('t', 'x'));
    const quoted = select('👍 tres');
    expect(quoted?.place).toEqual({ message_id: 't-question', start: 12, end: 18 });
    expect(quoted?.author).toBe('user');
  });

  it('counts all the texts of a reply, without its reasoning', async () => {
    const message = reply('t', 'uno');
    message.parts.unshift({ kind: 'reasoning', text: 'dos', source: null });
    message.parts.push({ kind: 'text', text: 'dos tres', source: null });
    await show(question('t', 'Hola'), message);
    expect(select('tres')?.place).toEqual({ message_id: 't-reply', start: 7, end: 11 });
    expect(select('uno', 'dos')?.place).toEqual({ message_id: 't-reply', start: 0, end: 6 });
  });

  it('offers nothing over two messages, a reply that is not complete, or no text', async () => {
    await show(question('t', 'Hola'), reply('t', 'Half', 'stopped'));
    expect(select('Half')).toBeNull();
    await showAgain(reply('t', 'Whole'));
    expect(select('Hola', 'Whole')).toBeNull();
    const range = document.createRange();
    range.selectNodeContents(page.querySelector('h2') as HTMLElement);
    expect(quoteOf(range, find)).toBeNull();
    range.collapse();
    expect(quoteOf(range, find)).toBeNull();
  });

  const showAgain = async (message: Message) => {
    TestBed.resetTestingModule();
    await show(question('t', 'Hola'), message);
  };
});
