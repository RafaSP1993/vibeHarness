import { Injectable, computed, inject, signal } from '@angular/core';
import { CoreService } from '../core/core.service';
import type { Conversation } from '../generated/Conversation';
import type { ProjectInfo } from '../generated/ProjectInfo';

/** The project on the screen and its conversations. */
@Injectable()
export class Workspace {
  private readonly core = inject(CoreService);

  readonly projects = signal<ProjectInfo[]>([]);
  /** Empty until it is read. */
  readonly id = signal('');
  readonly current = computed(() => this.projects().find((one) => one.id === this.id()) ?? null);
  readonly conversations = signal<Conversation[]>([]);
  readonly more = signal<string | null>(null);
  /** Instructions that are not saved, with the version that they change. */
  readonly drafts = new Map<string, { version: number; body: string }>();

  choose(id: string): void {
    this.id.set(id);
    this.conversations.set([]);
    this.more.set(null);
  }

  /** Reads the newest ones, or `all` the shown ones to forget those that no longer exist. */
  async read(all: boolean): Promise<void> {
    const projects = await this.core.projects();
    this.projects.set(projects);
    if (!this.current()) this.choose(projects[0].id);
    const id = this.id();
    let { items, next_cursor: next } = await this.core.conversations(id);
    while (all && next !== null && items.length < this.conversations().length) {
      const page = await this.core.conversations(id, next);
      items = join(items, page.items);
      next = page.next_cursor;
    }
    if (this.id() !== id) return;
    const known = this.conversations();
    this.conversations.set(all ? items : join(items, known));
    if (all || known.length <= items.length) this.more.set(next);
  }

  async showMore(): Promise<void> {
    const id = this.id();
    const page = await this.core.conversations(id, this.more());
    if (this.id() !== id) return;
    this.conversations.update((known) => join(known, page.items));
    this.more.set(page.next_cursor);
  }

  async rename({ id, version }: Conversation, title: string): Promise<void> {
    const renamed = await this.core.renameConversation(id, version, title);
    this.conversations.update((all) => all.map((one) => (one.id === id ? renamed : one)));
  }

  /** `false` if the user says no. */
  async delete({ id }: Conversation): Promise<boolean> {
    const deleted = await this.core.deleteConversation(id);
    if (deleted) this.conversations.update((all) => all.filter((one) => one.id !== id));
    return deleted;
  }

  async renameProject({ id, version }: ProjectInfo, name: string): Promise<void> {
    const renamed = await this.core.renameProject(id, version, name);
    this.projects.update((all) => all.map((one) => (one.id === id ? renamed : one)));
  }

  async deleteProject({ id }: ProjectInfo): Promise<boolean> {
    const deleted = await this.core.deleteProject(id);
    if (deleted) {
      this.projects.update((all) => all.filter((one) => one.id !== id));
      this.drafts.delete(id);
    }
    return deleted;
  }
}

function join(first: Conversation[], second: Conversation[]): Conversation[] {
  const ids = new Set(first.map((one) => one.id));
  return [...first, ...second.filter((one) => !ids.has(one.id))];
}
