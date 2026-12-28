import { Component, ElementRef, computed, input, output, signal, viewChild } from '@angular/core';

/** Where the user writes. The text stays until the core accepts it. */
@Component({
  selector: 'app-composer',
  templateUrl: './composer.component.html',
  styleUrl: './composer.component.scss',
})
export class ComposerComponent {
  /** Each conversation keeps its own unsent text. */
  readonly conversation = input.required<string | null>();
  readonly running = input(false);
  /** Says if the core accepted the text. */
  readonly send = input.required<(text: string) => Promise<boolean>>();
  readonly stopped = output();

  private readonly box = viewChild.required<ElementRef<HTMLTextAreaElement>>('box');
  private readonly drafts = signal<Partial<Record<string, string>>>({});
  private readonly key = computed(() => this.conversation() ?? '');
  protected readonly text = computed(() => this.drafts()[this.key()] ?? '');
  protected readonly sending = signal(false);

  focus(): void {
    this.box().nativeElement.focus();
  }

  protected write(text: string): void {
    this.keep(this.key(), text);
  }

  protected press(event: KeyboardEvent): void {
    // An Enter that ends a composed character is not an order to send.
    if (event.key !== 'Enter' || event.shiftKey || event.isComposing) return;
    event.preventDefault();
    if (!event.repeat) void this.submit();
  }

  protected async submit(): Promise<void> {
    const key = this.key();
    const text = this.text();
    if (!text.trim() || this.running() || this.sending()) return;
    this.sending.set(true);
    const accepted = await this.send()(text).catch(() => false);
    this.sending.set(false);
    if (accepted && this.drafts()[key] === text) this.keep(key, '');
  }

  private keep(key: string, text: string): void {
    this.drafts.update((drafts) => ({ ...drafts, [key]: text }));
  }
}
