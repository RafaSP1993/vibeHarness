// @ts-check
const angular = require('angular-eslint');
const tseslint = require('typescript-eslint');

const NO_HTML = 'Text never becomes HTML. Use <app-safe-text>, or bind `textContent`.';

const HTML_SINKS = String.raw`/^\[?((inner|outer)HTML|insertAdjacentHTML|srcdoc|setHTML(Unsafe)?|parseHTMLUnsafe|createContextualFragment|DOMParser|bypassSecurityTrust.*)\]?$/`;

module.exports = tseslint.config(
  { ignores: ['src/app/generated/**'] },
  {
    files: ['**/*.ts'],
    extends: [
      ...tseslint.configs.strict,
      ...tseslint.configs.stylistic,
      ...angular.configs.tsRecommended,
    ],
    processor: angular.processInlineTemplates,
    rules: {
      '@typescript-eslint/no-extraneous-class': ['error', { allowWithDecorator: true }],
      'no-restricted-syntax': [
        'error',
        {
          // Everything that turns text into HTML, named as a property or in a text.
          selector: `:matches(Identifier[name=${HTML_SINKS}], Literal[value=${HTML_SINKS}], TemplateElement[value.raw=${HTML_SINKS}])`,
          message: NO_HTML,
        },
        {
          selector: 'MemberExpression[object.name="document"][property.name=/^write(ln)?$/]',
          message: NO_HTML,
        },
      ],
    },
  },
  {
    files: ['**/*.html'],
    extends: [...angular.configs.templateRecommended, ...angular.configs.templateAccessibility],
    rules: {
      'no-restricted-syntax': [
        'error',
        {
          selector: ':matches(BoundAttribute, TextAttribute)[name=/^((inner|outer)HTML|srcdoc)$/i]',
          message: NO_HTML,
        },
      ],
    },
  },
);
