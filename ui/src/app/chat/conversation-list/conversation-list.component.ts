import { Component, input, output } from '@angular/core';
import type { Conversation } from '../../generated/Conversation';

@Component({
  selector: 'app-conversation-list',
  templateUrl: './conversation-list.component.html',
  styleUrl: './conversation-list.component.scss',
})
export class ConversationListComponent {
  readonly conversations = input.required<Conversation[]>();
  readonly selected = input.required<string | null>();
  readonly more = input(false);
  /** `null` for a new one. */
  readonly chosen = output<string | null>();
  readonly moreAsked = output();
}
