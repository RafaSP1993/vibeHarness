import { Component, ElementRef, afterNextRender, input, output, viewChild } from '@angular/core';

/** Changes a name in its place. It stays open until the name is saved. */
@Component({
  selector: 'app-name-editor',
  template: `
    <label class="visually-hidden" for="name">Nombre</label>
    <input
      #box
      id="name"
      class="form-control form-control-sm"
      dir="auto"
      maxlength="100"
      aria-describedby="name-keys"
      [value]="value()"
      (keydown.enter)="submit($event)"
      (keydown.escape)="closed.emit()"
    />
    <span id="name-keys" class="small text-body-secondary">Intro guarda. Esc cancela.</span>
  `,
})
export class NameEditorComponent {
  readonly value = input('');
  /** Says if the core accepted it. */
  readonly save = input.required<(name: string) => Promise<boolean>>();
  readonly closed = output();

  private readonly box = viewChild.required<ElementRef<HTMLInputElement>>('box');
  private saving = false;

  constructor() {
    afterNextRender(() => {
      this.box().nativeElement.focus();
      this.box().nativeElement.select();
    });
  }

  protected async submit(event: Event): Promise<void> {
    event.preventDefault();
    const name = this.box().nativeElement.value.trim();
    // An Enter that ends a composed character is not an order to save.
    if (!name || this.saving || (event as KeyboardEvent).isComposing) return;
    this.saving = true;
    const saved = await this.save()(name);
    this.saving = false;
    if (saved) this.closed.emit();
  }
}
