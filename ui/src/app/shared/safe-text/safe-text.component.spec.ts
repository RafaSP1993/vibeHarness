import { button, refusal, render } from '../../testing';
import { SafeTextComponent } from './safe-text.component';

const ALLOWED =
  'app-pieces, p, div, ul, ol, li, blockquote, pre, code, hr, br, strong, em, del, bdi, button, ' +
  'table, thead, tbody, tr, th, td, span';

describe('SafeTextComponent', () => {
  const openLink = vi.fn(() => Promise.resolve());
  const show = async (text: string) => {
    const { page, fixture } = await render(SafeTextComponent, { openLink }, (created) => {
      created.componentRef.setInput('text', text);
      return created.whenStable();
    });
    return { page, fixture };
  };

  beforeEach(() => vi.clearAllMocks());

  it.each([
    '<script>alert(1)</script>',
    '<img src=x onerror=alert(1)>',
    'a <img src="https://evil.example/x.png"> b',
    '<svg onload=alert(1)><a xlink:href="javascript:alert(1)">x</a></svg>',
    '<iframe src="https://evil.example"></iframe>',
    '<a href="https://evil.example" onclick="alert(1)">x</a>',
    '<style>*{display:none}</style>',
    '<form action="https://evil.example"><input name=key></form>',
    '<math><mi//xlink:href="data:x,<script>alert(4)</script>">',
    '<!-- --><b onmouseover=alert(1)>x</b>',
    '[x](javascript:alert(1))',
    '[x](JaVaScRiPt:alert(1))',
    '[x](java&#x73;cript:alert(1))',
    '[x](\u0001javascript:alert(1))',
    '[x](data:text/html,<script>alert(1)</script>)',
    '[x](vbscript:x)',
    '[x](file:///C:/Windows/win.ini)',
    '[x](//evil.example/x)',
    '[x](ms-msdt:/id)',
    '[x](https://user:pass@evil.example)',
    '<javascript:alert(1)>',
    '[x]: javascript:alert(1)\n\n[x]',
    '![x](https://evil.example/pixel.png?data=1)',
    '![x](data:image/svg+xml;base64,PHN2Zy8+)',
    '| a |\n|---|\n| <img src=x onerror=alert(1)> |',
    '`<img src=x>`\n\n```html" onload="alert(1)\n<script>alert(1)</script>\n```',
    '- <script>x</script>\n> <img src=x>',
    '{{constructor.constructor("alert(1)")()}} {{1+1}}',
    '> '.repeat(10_000) + '<img src=x>',
  ])('turns the attack %j into text', async (text) => {
    const { page } = await show(text);
    for (const element of page.querySelectorAll('*')) {
      expect(element.matches(ALLOWED), element.tagName).toBe(true);
      for (const { name } of element.attributes) {
        expect(name).toMatch(/^(class|type|role|aria-level|start|_ng\S+|ng-\S+)$/);
      }
    }
    expect(page.querySelector('button')).toBeNull();
  });

  it('shows HTML as it was written', async () => {
    const { page } = await show('a <b onclick="x">hi</b> c');
    expect(page.textContent).toBe('a <b onclick="x">hi</b> c');
  });

  it('shows an image as its description and address', async () => {
    const { page } = await show('![a cat](https://evil.example/pixel.png)');
    expect(page.textContent).toBe('Imagen: a cat (https://evil.example/pixel.png)');
  });

  it.each([
    ['[a]: https://evil.example "HIDDEN"\n\nb', 'HIDDEN'],
    ['[a](https://ok.example "HIDDEN")', 'HIDDEN'],
    ['![a](https://ok.example "HIDDEN")', 'HIDDEN'],
    ['```sh HIDDEN\nls\n```', 'sh HIDDEN'],
    ['| a |\n|---|\n| b | HIDDEN |', 'HIDDEN'],
    ['| a |\n|---|\n| b \\| c |', 'b | c'],
    ['<!-- HIDDEN -->', 'HIDDEN'],
  ])('leaves nothing of %j out', async (text, expected) => {
    const { page } = await show(text);
    expect(page.textContent).toContain(expected);
  });

  it.each(['\u202Ex', '\u2069\u202Ex', '&#x2069;&#x202e;x', '`\u2069\u202E`', '\u200F1'])(
    'does not let the link text %j change the order of the host',
    async (text) => {
      const { page } = await show(`[${text}](https://evil.example)`);
      expect(page.querySelector('button')?.textContent).toMatch(
        /U\+[\dA-F]{4}.*\(evil\.example\)$/,
      );
      expect(page.textContent).not.toMatch(/[\u200E\u200F\u202A-\u202E\u2066-\u2069]/);
    },
  );

  it('does not open a link while Enter is held', async () => {
    const { page } = await show('[a](https://ok.example)');
    for (const repeat of [false, true]) {
      const enter = new KeyboardEvent('keydown', { key: 'Enter', repeat, cancelable: true });
      page.querySelector('button')?.dispatchEvent(enter);
      expect(enter.defaultPrevented).toBe(repeat);
    }
  });

  it('shows normal text, marks and code', async () => {
    const text =
      '# Title\n\nOne *two* **three** ~~four~~ `five`\n\n```js\na < b\n```\n\n> six\n\n---';
    const { page } = await show(text);
    const find = (selector: string) => page.querySelector(selector)?.textContent;
    expect(find('[role=heading][aria-level="3"]')).toBe('Title');
    expect(find('em')).toBe('two');
    expect(find('strong')).toBe('three');
    expect(find('del')).toBe('four');
    expect(find('p code')).toBe('five');
    expect(find('pre')).toBe('a < b');
    expect(find('blockquote')).toBe('six');
    expect(page.querySelector('hr')).not.toBeNull();
  });

  it('shows lists and tables', async () => {
    const { page } = await show(
      '3. a\n4. b\n\n- [x] c\n- [ ] d\n\n| e | f |\n|---|---|\n| g | h |',
    );
    const texts = (selector: string) =>
      [...page.querySelectorAll(selector)].map((element) => element.textContent.trim());
    expect(page.querySelector('ol')?.start).toBe(3);
    expect(texts('ol > li')).toEqual(['a', 'b']);
    expect(texts('ul > li')).toEqual(['☑ c', '☐ d']);
    expect(texts('th')).toEqual(['e', 'f']);
    expect(texts('td')).toEqual(['g', 'h']);
  });

  it('shows where a link really goes and asks the core to open it', async () => {
    const { page, fixture } = await show(
      '[https://bank.example](https://evil.example/a?b=1) [\u202Ex](https://bänk.example)',
    );
    expect(page.textContent).toContain('https://bank.example (evil.example)');
    expect(page.textContent).toContain('(xn--bnk-qla.example)');
    expect(page.querySelectorAll('button > bdi').length).toBe(4);
    button(page, 'evil.example').click();
    await fixture.whenStable();
    expect(openLink.mock.calls).toEqual([['https://evil.example/a?b=1']]);

    openLink.mockRejectedValueOnce(refusal('link_not_opened'));
    button(page, 'evil.example').click();
    await fixture.whenStable();
    expect(page.querySelector('[role=alert]')?.textContent).toContain('enlace');
  });

  it('follows the text while it grows', async () => {
    const { page, fixture } = await show('**a');
    expect(page.textContent).toBe('**a');
    fixture.componentRef.setInput('text', '**a**');
    await fixture.whenStable();
    expect(page.querySelector('strong')?.textContent).toBe('a');
  });
});
