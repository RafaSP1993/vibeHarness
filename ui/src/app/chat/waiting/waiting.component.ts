import {
  Component,
  ElementRef,
  Injector,
  afterNextRender,
  computed,
  effect,
  inject,
  input,
  output,
  signal,
  viewChild,
} from '@angular/core';
import type { ModelChoice } from '../../generated/ModelChoice';
import type { TurnStatus } from '../../generated/TurnStatus';
import type { WaitingMessage } from '../../generated/WaitingMessage';
import { QuotedComponent } from '../quote/quoted.component';

interface Edit {
  id: string;
  before: string;
  text: string;
}

/** The messages that wait until the reply before them ends. */
@Component({
  selector: 'app-waiting',
  imports: [QuotedComponent],
  templateUrl: './waiting.component.html',
  styleUrl: './waiting.component.scss',
})
export class WaitingComponent {
  private readonly injector = inject(Injector);

  /** `null` while its messages are being read. */
  readonly conversation = input.required<string | null>();
  readonly messages = input.required<WaitingMessage[]>();
  readonly models = input.required<ModelChoice[]>();
  /** The one of the conversation. */
  readonly model = input.required<string>();
  /** How the last turn ended. */
  readonly last = input.required<TurnStatus | null>();
  /** Says if the core accepted the text. */
  readonly save = input.required<(id: string, version: number, text: string) => Promise<boolean>>();
  readonly sentNow = output<string>();
  readonly removed = output<string>();
  /** The text of an edit whose message was already sent. */
  readonly late = output<string>();

  /** By conversation: the user can look at another one and come back. */
  private readonly edits = signal<Partial<Record<string, Edit>>>({});
  protected readonly editing = computed(() => this.edits()[this.conversation() ?? ''] ?? null);
  protected readonly saving = signal(false);
  protected readonly held = computed(() => {
    switch (this.last()) {
      case 'interrupted':
        return 'Sin enviar: la app se cerró';
      case 'failed':
        return 'Sin enviar: la respuesta falló';
      default:
        return 'Sin enviar';
    }
  });
  private readonly box = viewChild<ElementRef<HTMLTextAreaElement>>('box');

  constructor() {
    effect(() => {
      const editing = this.editing();
      if (!editing || this.messages().some((one) => one.id === editing.id)) return;
      this.change(null);
      if (editing.text !== editing.before) this.late.emit(editing.text);
    });
  }

  /** `null` if it does not change it. */
  protected newModel(one: WaitingMessage): string | null {
    if (one.model_id === null || one.model_id === this.model()) return null;
    return this.models().find((model) => model.id === one.model_id)?.name ?? null;
  }

  protected edit(one: WaitingMessage): void {
    this.change({ id: one.id, before: one.text, text: one.text });
    const read = () => this.box()?.nativeElement.focus();
    afterNextRender({ read }, { injector: this.injector });
  }

  protected write(text: string): void {
    const editing = this.editing();
    if (editing) this.change({ ...editing, text });
  }

  protected change(edit: Edit | null): void {
    const id = this.conversation();
    if (id !== null) this.edits.update((edits) => ({ ...edits, [id]: edit ?? undefined }));
  }

  protected async submit(one: WaitingMessage): Promise<void> {
    const text = this.editing()?.text;
    if (!text?.trim() || this.saving()) return;
    this.saving.set(true);
    const conversation = this.conversation() ?? '';
    const saved = await this.save()(one.id, one.version, text);
    this.saving.set(false);
    // The user can be in another conversation by now.
    if (saved && this.edits()[conversation]?.id === one.id) {
      this.edits.update((edits) => ({ ...edits, [conversation]: undefined }));
    }
  }
}
