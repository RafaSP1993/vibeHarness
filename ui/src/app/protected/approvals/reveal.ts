import { Component, computed, input } from '@angular/core';

export interface Part {
  text: string;
  /** The text is the code of a character that would not be seen. */
  code: boolean;
}

/** Control, format, unassigned, private and lone surrogate characters, and unusual spaces. */
const HIDDEN = /(?! )[\p{C}\p{Z}\p{Default_Ignorable_Code_Point}\u2800]/u;
/** Marks that go through or around other characters. */
const COVERING = /[\p{Me}\u0334-\u0338\u20D2-\u20DF\u20E5-\u20EF]/u;
const MARK = /\p{M}/u;
/** More marks than any language needs on one letter climb over the lines above. */
const MAX_MARKS = 2;

/** Separates what can be read from what hides, covers or reorders text. */
export function reveal(text: string, oneLine = false): Part[] {
  const parts: Part[] = [];
  let seen = '';
  let marks = MAX_MARKS;
  for (const character of text) {
    marks = MARK.test(character) ? marks + 1 : 0;
    const layout = !oneLine && (character === '\n' || character === '\t');
    const strange = HIDDEN.test(character) || COVERING.test(character) || marks > MAX_MARKS;
    if (layout || !strange) {
      seen += character;
      continue;
    }
    if (seen) parts.push({ text: seen, code: false });
    seen = '';
    const code = character.codePointAt(0) ?? 0;
    parts.push({ text: `U+${code.toString(16).toUpperCase().padStart(4, '0')}`, code: true });
  }
  if (seen) parts.push({ text: seen, code: false });
  return parts;
}

/** Shows text whole, with its hidden characters as codes. */
@Component({
  selector: 'app-reveal',
  // Characters keep the order in which they are sent, also in languages written from the right.
  styles: `
    :host {
      direction: ltr;
      unicode-bidi: isolate-override;
      white-space: pre-wrap;
    }
    :host * {
      unicode-bidi: inherit;
    }
  `,
  // Bound, because spaces of the template would look like part of the text.
  template: `
    @for (part of parts(); track $index) {
      @if (part.code) {
        <mark [textContent]="part.text"></mark>
      } @else {
        <span [textContent]="part.text"></span>
      }
    }
  `,
})
export class RevealComponent {
  readonly text = input.required<string>();
  /** Shows line breaks as codes too, so that the text cannot add false lines. */
  readonly oneLine = input(false);
  protected readonly parts = computed(() => reveal(this.text(), this.oneLine()));
}
