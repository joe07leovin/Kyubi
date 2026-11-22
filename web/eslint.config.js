// The guides named in README.md, enforced: Rules of React (react-hooks), Google TypeScript
// style through typescript-eslint strict and stylistic type-checked rules, accessibility
// (jsx-a11y), every visible word from the strings file (react/jsx-no-literals) and no numbers
// in code (no-magic-numbers) beyond a short reasoned allow-list.
import js from '@eslint/js';
import tseslint from 'typescript-eslint';
import react from 'eslint-plugin-react';
import reactHooks from 'eslint-plugin-react-hooks';
import jsxA11y from 'eslint-plugin-jsx-a11y';
import globals from 'globals';

// Syntax refused everywhere.
const always = [
  { selector: 'Literal[value=/\u2014/], TemplateElement[value.raw=/\u2014/]', message: 'Use commas, colons, parentheses or hyphens instead of em dashes.' },
  { selector: 'JSXAttribute[name.name="style"]', message: 'Use shared CSS and central design tokens, never inline styles.' },
  // A change sent from an effect runs again on every remount (and twice in StrictMode): a second
  // recovery key, a second upload. Changes are sent from a person's action only.
  {
    selector: "CallExpression[callee.name='useEffect'] CallExpression[callee.name=/^(recoveryKey|createAdmin|installPlugins|finishFirstRun|signIn|uploadFiles|engineChange)$/], CallExpression[callee.name='useEffect'] CallExpression[callee.property.name=/^(apply|review|upload|install|finish)/]",
    message: 'No POST from an effect: send a change from a person\'s action (an effect runs again on a remount).',
  },
];
// Timers start in one module (src/app/timers.ts), where every wait can be stopped.
const timersHere = { selector: "CallExpression[callee.name=/^set(Timeout|Interval)$/], CallExpression[callee.property.name=/^set(Timeout|Interval)$/]", message: 'Start timers through src/app/timers.ts (after, every, sleep).' };
// Tests type as a person does (userEvent.type), not by setting the value. These files predate
// the rule and are converted as they are next changed.
const typedByValue = ['src/app/App.test.tsx', 'src/app/NameGroups.test.tsx', 'src/features/auth/FirstRun.test.tsx', 'src/features/decisions/DecisionsScreen.test.tsx', 'src/features/model/Drawings.test.tsx', 'src/features/model/ModelScreen.test.tsx', 'src/features/model/Schemas.test.tsx', 'src/features/rules/AskRule.test.tsx', 'src/features/settings/SettingsScreen.test.tsx', 'src/features/setup/ConnectionStep.test.tsx', 'src/features/setup/SetupScreen.test.tsx', 'src/features/site/SiteScreen.test.tsx', 'src/features/site/Trends.test.tsx'];
const typeLikeAPerson = { selector: "CallExpression[callee.object.name='fireEvent'][callee.property.name='change']", message: 'Type with userEvent.type, as a person does.' };

export default tseslint.config(
  { ignores: ['dist', 'node_modules', 'cypress/screenshots', 'cypress/videos'] },
  js.configs.recommended,
  ...tseslint.configs.strictTypeChecked,
  ...tseslint.configs.stylisticTypeChecked,
  {
    languageOptions: {
      parserOptions: { projectService: true, tsconfigRootDir: import.meta.dirname },
      globals: { ...globals.browser },
    },
  },
  {
    files: ['**/*.{ts,tsx}'],
    plugins: { react, 'react-hooks': reactHooks, 'jsx-a11y': jsxA11y },
    settings: { react: { version: 'detect' } },
    rules: {
      ...reactHooks.configs.recommended.rules,
      ...jsxA11y.flatConfigs.strict.rules,
      'react/jsx-no-literals': ['error', { noStrings: true, ignoreProps: true, noAttributeStrings: false }],
      'react/jsx-key': 'error',
      'no-restricted-syntax': ['error', ...always, timersHere],
      'react/no-array-index-key': 'error',
      // 0 and 1 are counting, -1 is "not found"; every other number is a setting or a token.
      'no-magic-numbers': ['error', { ignore: [-1, 0, 1], ignoreArrayIndexes: true, ignoreDefaultValues: true, enforceConst: true }],
      '@typescript-eslint/no-explicit-any': 'error',
      '@typescript-eslint/no-non-null-assertion': 'error',
      // `as` only at the checked API boundary (src/api/decode.ts), which turns this off.
      '@typescript-eslint/consistent-type-assertions': ['error', { assertionStyle: 'never' }],
    },
  },
  {
    // One-way imports: a feature never reaches into another feature (from src/features/<f>/,
    // "../<other>/" is another feature); shared parts live in components, api, app and strings.
    files: ['src/features/**/*.{ts,tsx}'],
    rules: {
      'no-restricted-imports': ['error', { patterns: [{ regex: '^\\.\\./[^.]', message: 'Features do not import each other; share through components or api.' }] }],
    },
  },
  {
    // Shared parts never import a feature or the app.
    files: ['src/components/**/*.{ts,tsx}', 'src/api/**/*.ts', 'src/strings/**/*.ts'],
    rules: {
      'no-restricted-imports': ['error', { patterns: [{ regex: '(^|/)(features|app)/', message: 'Shared parts do not import features or the app.' }] }],
    },
  },
  {
    files: ['src/api/decode.ts'],
    rules: { '@typescript-eslint/consistent-type-assertions': ['error', { assertionStyle: 'as', objectLiteralTypeAssertions: 'never' }] },
  },
  {
    files: ['**/*.test.{ts,tsx}', 'src/test/**', 'cypress/**', 'tools/**', '*.config.{ts,js}'],
    rules: { 'no-magic-numbers': 'off', 'react/jsx-no-literals': 'off' },
  },
  {
    // Tests wait with timers of their own; they type as a person does.
    files: ['**/*.test.{ts,tsx}', 'src/test/**', 'cypress/**', 'tools/**'],
    rules: { 'no-restricted-syntax': ['error', ...always, typeLikeAPerson] },
  },
  {
    files: typedByValue,
    rules: { 'no-restricted-syntax': ['error', ...always] },
  },
  {
    files: ['src/app/timers.ts', '*.config.ts'],
    rules: { 'no-restricted-syntax': ['error', ...always] },
  },
  {
    files: ['*.config.{js,mjs}'],
    ...tseslint.configs.disableTypeChecked,
  },
);
