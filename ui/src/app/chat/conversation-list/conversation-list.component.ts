import {
  Component,
  ElementRef,
  Injector,
  afterNextRender,
  inject,
  input,
  output,
  signal,
} from '@angular/core';
import type { Conversation } from '../../generated/Conversation';
import type { FoundConversation } from '../../generated/FoundConversation';
import { NameEditorComponent } from '../../shared/name-editor.component';

@Component({
  selector: 'app-conversation-list',
  imports: [NameEditorComponent],
  templateUrl: './conversation-list.component.html',
  styleUrl: './conversation-list.component.scss',
})
export class ConversationListComponent {
  private readonly injector = inject(Injector);
  private readonly host = inject<ElementRef<HTMLElement>>(ElementRef);

  readonly conversations = input.required<Conversation[]>();
  /** The result of a search, which takes the place of the list. */
  readonly found = input<FoundConversation[] | null>(null);
  readonly selected = input.required<string | null>();
  readonly more = input(false);
  /** Says if the core accepted the title. */
  readonly rename = input.required<(one: Conversation, title: string) => Promise<boolean>>();
  readonly chosen = output<Conversation>();
  readonly deleted = output<Conversation>();
  readonly moreAsked = output();

  /** The conversation with its options open. */
  protected readonly options = signal<string | null>(null);
  protected readonly renaming = signal<string | null>(null);

  protected toggle(id: string): void {
    this.options.set(this.options() === id ? null : id);
  }

  /** Reads the conversation again on each attempt, because its version can change. */
  protected save(id: string): (title: string) => Promise<boolean> {
    return (title) => {
      const one = this.conversations().find((one) => one.id === id);
      return one ? this.rename()(one, title) : Promise.resolve(false);
    };
  }

  protected closeRenaming(id: string): void {
    this.renaming.set(null);
    this.options.set(null);
    const read = () =>
      this.host.nativeElement.querySelector<HTMLElement>(`#options-${CSS.escape(id)}`)?.focus();
    afterNextRender({ read }, { injector: this.injector });
  }
}
