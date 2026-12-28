import { Marked, type Token, type Tokens } from 'marked';

/** The only things that the text of a model can become. */
export type Piece =
  | { kind: 'text' | 'code'; text: string }
  | { kind: 'codeblock'; info: string; text: string }
  | { kind: 'break' | 'rule' }
  | { kind: 'paragraph' | 'plain' | 'quote' | 'strong' | 'em' | 'del'; pieces: Piece[] }
  | { kind: 'heading'; level: number; pieces: Piece[] }
  | { kind: 'link'; url: string; host: string; pieces: Piece[] }
  | { kind: 'list'; start: number | null; items: Piece[][] }
  | { kind: 'table'; header: Piece[][]; rows: Piece[][][] };

export const MAX_LENGTH = 1_000_000;
const MAX_DEPTH = 20;
export const MAX_PIECES = 20_000;
/** Some texts take `marked` a time that grows with the square of their length. */
const MAX_TIME = 1000;
export const MAX_LIST_COST = 200_000_000;
/** Characters that change the order of what follows them. */
const ORDER = /[\u061C\u200E\u200F\u202A-\u202E\u2066-\u2069]/g;

class TooComplex extends Error {}

let deadline = 0;
const onTime = (): false => {
  if (performance.now() > deadline) throw new TooComplex();
  // `marked` goes on with its own function.
  return false;
};
// It tries these two before anything else, in each block and each piece of a line.
const markdown = new Marked({ gfm: true, tokenizer: { space: onTime, escape: onTime } });

/** A paragraph, a list, or the space between them. */
export interface Block {
  type: string;
  /** What was read, with the line ends as `\n`. */
  raw: string;
  /** One, or none for a space. */
  pieces: Piece[];
  count: number;
}

/** Reads Markdown. Text beyond the limits stays as it was written. */
export function toPieces(text: string): Piece[] {
  const fits = text.length <= MAX_LENGTH && listCost(text) <= MAX_LIST_COST;
  const blocks = fits && reader.blocks(text);
  return blocks ? blocks.flatMap((block) => block.pieces) : [{ kind: 'text', text }];
}

export const reader = {
  /** `null` if it is too complex. The length and the cost of its lists must be checked before. */
  blocks(text: string): Block[] | null {
    try {
      deadline = performance.now() + MAX_TIME;
      return new Reader().blocks(markdown.lexer(text));
    } catch (error) {
      // `marked` runs out of stack with enough nesting.
      if (error instanceof TooComplex || error instanceof RangeError) return null;
      throw error;
    }
  },
};

/** The lines of a list item also take that long, but `marked` does not stop between them. */
export function listCost(text: string): number {
  let cost = 0;
  let inItem = false;
  let lines = 0;
  let length = 0;
  const close = () => {
    if (inItem) cost += lines * (5 * lines + length);
    lines = length = 0;
  };
  for (const raw of text.split(/\r\n?|\n/)) {
    const line = raw.replace(/^ {0,3}(?:> ?)+/, '');
    const marker = /^([ \t]*)(?:[-*+]|\d+[.)])(?:[ \t]|$)/.exec(line);
    if (/^[ \t]*$/.test(line) || marker?.[1] === '') close();
    if (marker) inItem = true;
    else if (!lines && /^\S/.test(line)) inItem = false;
    lines++;
    length += line.length;
  }
  close();
  return cost;
}

class Reader {
  private count = 1;
  private inLink = false;

  blocks(tokens: Token[]): Block[] {
    return tokens.map((token) => {
      const before = this.count;
      if (++this.count > MAX_PIECES) throw new TooComplex();
      const piece = this.one(token as Tokens.Generic, 2);
      const { type, raw } = token;
      return { type, raw, pieces: piece ? [piece] : [], count: this.count - before };
    });
  }

  private read(tokens: Token[] | undefined, depth: number): Piece[] {
    // An empty cell or list item counts too.
    if (depth > MAX_DEPTH || ++this.count > MAX_PIECES) throw new TooComplex();
    const pieces: Piece[] = [];
    for (const token of tokens ?? []) {
      if (++this.count > MAX_PIECES) throw new TooComplex();
      const piece = this.one(token as Tokens.Generic, depth + 1);
      if (piece) pieces.push(piece);
    }
    return pieces;
  }

  private one(token: Tokens.Generic, depth: number): Piece | null {
    const inside = () => this.read(token.tokens, depth);
    const field = (name: string) => String(token[name] ?? '');
    const title = token['title'] ? ` "${field('title')}"` : '';
    switch (token.type) {
      case 'space':
        return null;
      case 'text':
        // Inside a list, a text holds other pieces.
        if (token.tokens) return { kind: 'plain', pieces: inside() };
        return this.text(decode(field('text')));
      case 'escape':
        return this.text(field('text'));
      case 'codespan':
        return { ...this.text(field('text')), kind: 'code' };
      case 'code':
        return { kind: 'codeblock', info: field('lang').trim(), text: field('text') };
      case 'br':
        return { kind: 'break' };
      case 'hr':
        return { kind: 'rule' };
      case 'paragraph':
      case 'strong':
      case 'em':
      case 'del':
        return { kind: token.type, pieces: inside() };
      case 'blockquote':
        return { kind: 'quote', pieces: inside() };
      case 'heading':
        // The screen already uses the first two levels.
        return {
          kind: 'heading',
          level: Math.min(Number(field('depth')) + 2, 6),
          pieces: inside(),
        };
      case 'checkbox':
        return this.text(token['checked'] ? '☑ ' : '☐ ');
      case 'link': {
        const url = webAddress(field('href'));
        if (!url) return this.text(token.raw);
        this.inLink = true;
        const pieces = inside();
        if (title) pieces.push(this.text(title));
        this.inLink = false;
        return { kind: 'link', url: url.href, host: url.host, pieces };
      }
      case 'image':
        return this.text(`Imagen: ${field('text')}${title} (${field('href')})`);
      case 'list': {
        const { items, ordered, start } = token as Tokens.List;
        return {
          kind: 'list',
          start: ordered ? Number(start) : null,
          items: items.map((item) => this.read(item.tokens, depth)),
        };
      }
      case 'table': {
        const { header, rows } = token as Tokens.Table;
        // `marked` leaves out the cells that do not fit.
        if (widest(token.raw) > header.length) return this.text(token.raw);
        const row = (cells: Tokens.TableCell[]) =>
          cells.map((cell) => this.read(cell.tokens, depth));
        return { kind: 'table', header: row(header), rows: rows.map(row) };
      }
      default:
        // HTML, definitions, and anything that a new version of `marked` could add.
        return this.text(token.raw);
    }
  }

  /** Inside a link nothing can change the order of the text, because the host comes after it. */
  private text(text: string): { kind: 'text'; text: string } {
    const code = (character: string) =>
      `U+${character.charCodeAt(0).toString(16).toUpperCase().padStart(4, '0')}`;
    return { kind: 'text', text: this.inLink ? text.replace(ORDER, code) : text };
  }
}

/** The most cells in a row of a table. */
function widest(table: string): number {
  const cells = (row: string) =>
    row
      .trim()
      .replace(/^\||(?<!\\)\|$/g, '')
      .split(/(?<!\\)\|/).length;
  return table.split('\n').reduce((most, row) => Math.max(most, cells(row)), 0);
}

/** Only complete web addresses, and without a user, which can look like a host. */
function webAddress(text: string): URL | null {
  const url = URL.parse(text);
  const web = url && /^https?:$/.test(url.protocol) && !url.username && !url.password;
  return web ? url : null;
}

const ENTITIES: Partial<Record<string, string>> = {
  amp: '&',
  lt: '<',
  gt: '>',
  quot: '"',
  apos: "'",
  nbsp: '\u00A0',
};

/** The result is only ever shown as text, so it needs no care with HTML. */
function decode(text: string): string {
  return text.replace(/&(?:#(\d{1,7})|#x([\da-f]{1,6})|([a-z]{2,4}));/gi, (raw, dec, hex, name) => {
    if (name) return ENTITIES[String(name)] ?? raw;
    const code = dec ? Number(dec) : parseInt(String(hex), 16);
    return code > 0 && code <= 0x10ffff ? String.fromCodePoint(code) : raw;
  });
}
