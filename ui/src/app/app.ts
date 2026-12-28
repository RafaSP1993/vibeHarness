import { Component } from '@angular/core';
import { ChatComponent } from './chat/chat.component';
import { ProtectedComponent } from './protected/protected.component';

@Component({
  selector: 'app-root',
  imports: [ChatComponent, ProtectedComponent],
  template: `
    @if (section) {
      <app-protected [section]="section" />
    } @else {
      <app-chat />
    }
  `,
})
export class App {
  // Changing it in the main window gives no permissions: the core checks the window.
  protected readonly section = location.hash.slice(1);
}
