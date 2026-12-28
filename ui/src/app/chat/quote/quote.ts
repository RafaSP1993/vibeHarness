import type { Author } from '../../generated/Author';
import type { Message } from '../../generated/Message';
import type { QuotePlace } from '../../generated/QuotePlace';
import { reader } from '../../shared/safe-text/pieces';

/** A quote before it is sent. The core copies the text again from the place. */
export interface Quoted {
  place: QuotePlace;
  text: string;
  author: Author;
}

/** What is selected of a text node. */
interface Selected {
  node: Text;
  from: number;
  to: number;
}

/** What is the same in the Markdown and on the screen. */
const WORDS = /[\p{L}\p{M}\p{N}\p{Extended_Pictographic}]/u;

/**
 * Finds the selected text in the saved one. The elements say from which message and part they are
 * with `data-message` and `data-part`. Without one message, there is no quote.
 */
export function quoteOf(range: Range, find: (id: string) => Message | undefined): Quoted | null {
  const selected = selectedNodes(range);
  const parts = [...new Set(selected.map(({ node }) => partOf(node)))];
  const ids = new Set(
    parts.map((part) => part?.closest<HTMLElement>('[data-message]')?.dataset['message']),
  );
  const [id] = ids;
  const message = ids.size === 1 && id ? find(id) : undefined;
  const [first, last] = [parts.at(0), parts.at(-1)];
  if (!message?.complete || !first || !last) return null;

  const cut = (part: HTMLElement) => {
    const text = message.parts[Number(part.dataset['part'])]?.text ?? '';
    return placeIn(
      part,
      text,
      selected.filter(({ node }) => part.contains(node)),
    );
  };
  // The core counts from the start of all the texts of the message.
  const before = (part: HTMLElement) =>
    message.parts
      .slice(0, Number(part.dataset['part']))
      .filter((one) => one.kind === 'text')
      .reduce((all, one) => all + one.text.length, 0);
  const start = before(first) + cut(first).start;
  const end = before(last) + cut(last).end;
  const all = message.parts
    .filter((one) => one.kind === 'text')
    .map((one) => one.text)
    .join('');
  const text = all.slice(start, end);
  const place = {
    message_id: message.id,
    start: characters(all.slice(0, start)),
    end: characters(all.slice(0, end)),
  };
  return text.trim() ? { place, text, author: message.author } : null;
}

const characters = (text: string) => [...text].length;
const partOf = (node: Text) => node.parentElement?.closest<HTMLElement>('[data-part]') ?? null;

/** The text nodes of `root` that come from a message. */
function textNodes(root: Node): Text[] {
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  const nodes: Text[] = [];
  if (root instanceof Text) nodes.push(root);
  while (walker.nextNode()) nodes.push(walker.currentNode as Text);
  // Angular leaves spaces between the elements, and some words are not of the message.
  return nodes.filter((node) => partOf(node) && !node.parentElement?.closest('.added'));
}

function selectedNodes(range: Range): Selected[] {
  return textNodes(range.commonAncestorContainer)
    .filter((node) => range.intersectsNode(node))
    .map((node) => ({
      node,
      from: node === range.startContainer ? range.startOffset : 0,
      to: node === range.endContainer ? range.endOffset : node.length,
    }))
    .filter(({ node, from, to }) => node.data.slice(from, to).trim());
}

function placeIn(part: HTMLElement, text: string, selected: Selected[]) {
  const whole = { start: 0, end: text.length };
  if (part.textContent === text) {
    const at = ({ node }: Selected) => {
      const nodes = textNodes(part);
      return nodes.slice(0, nodes.indexOf(node)).reduce((all, one) => all + one.length, 0);
    };
    const [first, last] = [selected[0], selected[selected.length - 1]];
    return { start: at(first) + first.from, end: at(last) + last.to };
  }
  const blocks = blocksOf(text);
  const shown = [...part.querySelectorAll<HTMLElement>(':scope > app-pieces')];
  if (blocks?.length !== shown.length) return whole;
  const places = shown.flatMap((element, i) => {
    const mine = selected.filter(({ node }) => element.contains(node));
    return mine.length ? [placeInBlock(element, blocks[i], mine)] : [];
  });
  return places.length ? { start: places[0].start, end: places[places.length - 1].end } : whole;
}

interface SourceBlock {
  type: string;
  raw: string;
  start: number;
}

/** The blocks that are shown, from the same reader that shows them. */
function blocksOf(text: string): SourceBlock[] | null {
  const blocks = reader.blocks(text);
  if (!blocks || blocks.map((block) => block.raw).join('') !== text) return null;
  let start = 0;
  return blocks.flatMap(({ type, raw, pieces }) => {
    const block = { type, raw, start };
    start += raw.length;
    return pieces.length ? [block] : [];
  });
}

/** The same words, in the same place among the equal ones. If not, the whole block. */
function placeInBlock(
  element: HTMLElement,
  { type, raw, start }: SourceBlock,
  selected: Selected[],
) {
  const nodes = textNodes(element);
  const [first, last] = [selected[0], selected[selected.length - 1]];
  const shown = nodes.map((node) => node.data).join('');
  const offset = (node: Text) =>
    nodes.slice(0, nodes.indexOf(node)).reduce((all, one) => all + one.length, 0);
  const from = offset(first.node) + first.from;
  const to = offset(last.node) + last.to;

  const wanted = words(shown.slice(from, to)).text;
  const all = words(shown).text;
  const before = words(shown.slice(0, from)).text.length;
  const source = words(withoutMarks(type, raw));
  const inShown = wanted ? places(all, wanted) : [];
  const inSource = wanted ? places(source.text, wanted) : [];
  const found = inShown.length === inSource.length ? inSource[inShown.indexOf(before)] : undefined;
  if (found === undefined) {
    const end = start + raw.trimEnd().length;
    return { start: start + (raw.length - raw.trimStart().length), end };
  }
  let begin = source.positions[found];
  let end = source.positions[found + wanted.length - 1] + 1;
  // The signs around the words, if they are the same.
  const lead = /^\s*(.*)$/su.exec(until(shown.slice(from, to)))?.[1] ?? '';
  if (lead && raw.slice(0, begin).endsWith(lead)) begin -= lead.length;
  const tail = after(shown.slice(from, to)).trimEnd();
  if (raw.startsWith(tail, end)) end += tail.length;
  return { start: start + begin, end: start + end };
}

/** The words without anything between them, and where each unit was. */
function words(text: string): { text: string; positions: number[] } {
  const positions: number[] = [];
  let found = '';
  let at = 0;
  for (const letter of text) {
    if (WORDS.test(letter)) {
      found += letter;
      for (let i = 0; i < letter.length; i++) positions.push(at + i);
    }
    at += letter.length;
  }
  return { text: found, positions };
}

/** What is before the first word, and after the last one. */
const until = (text: string) => text.slice(0, words(text).positions[0]);
const after = (text: string) => text.slice((words(text).positions.at(-1) ?? -1) + 1);

function places(text: string, wanted: string): number[] {
  const found: number[] = [];
  for (let at = text.indexOf(wanted); at >= 0; at = text.indexOf(wanted, at + 1)) found.push(at);
  return found;
}

/** Spaces instead of the words that Markdown does not show. */
function withoutMarks(type: string, raw: string): string {
  const blank = (text: string) => ' '.repeat(text.length);
  if (type === 'code') return raw.replace(/^ {0,3}(?:`{3,}|~{3,}).*/, blank);
  return raw
    .replace(/^[ \t>]*(?:[-*+]|\d+[.)])(?=[ \t])/gm, blank)
    .replace(/\]\([^)\n]*\)/g, blank);
}
