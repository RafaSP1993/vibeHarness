import { Component, input, output } from '@angular/core';
import type { Piece } from './pieces';

/** Draws each piece with a fixed element. There is no way to add another one. */
@Component({
  selector: 'app-pieces',
  templateUrl: './pieces.component.html',
  styles: `
    :host {
      display: contents;
    }
  `,
})
export class PiecesComponent {
  readonly pieces = input.required<Piece[]>();
  readonly opened = output<string>();

  protected ignoreRepeated(event: KeyboardEvent): void {
    if (event.repeat) event.preventDefault();
  }
}
