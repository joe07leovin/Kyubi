import stylelint from 'stylelint';

const interactive = ['button', 'a[href]', 'summary', 'input', 'select', 'textarea'];
const focusRule = 'kyubi/interactive-focus';
const motionRule = 'kyubi/motion';
const tokensRule = 'kyubi/tokens-only';
// Colour, type and edge properties take a token (var()) or a keyword, never an ad-hoc value.
const tokenProps = /^(color|background(-color)?|border(-(top|bottom|left|right|block-start|block-end|inline-start|inline-end))?(-color)?|outline(-color)?|fill|stroke|font(-size|-weight|-family)?|line-height|box-shadow)$/;
const keywords = new Set(['inherit', 'initial', 'unset', 'currentcolor', 'transparent', 'none', '0', 'normal']);
const edgesRule = 'kyubi/edge-borders';
// Borders take the edge tokens (and the action, selection and focus ones), never a state colour:
// a state is a tinted ground (owner 2026-11-22).
const stateTokens = /var\(--(signal|gilt|sage|status-[a-z]+|tint-[a-z]+)\)/;
const dashRule = 'kyubi/no-dashed-edges';
const plugins = [
  // A dashed or dotted edge reads as a state; a state is a tinted ground with its words (owner 2026-11-22).
  stylelint.createPlugin(dashRule, () => (root, result) => {
    root.walkDecls((declaration) => {
      if (/^(border|outline)(-|$)/.test(declaration.prop) && /\b(dashed|dotted)\b/.test(declaration.value)) {
        stylelint.utils.report({ ruleName: dashRule, result, node: declaration, message: `${declaration.prop} must not be dashed or dotted; tint the ground and say the state in words` });
      }
    });
  }),
  stylelint.createPlugin(edgesRule, () => (root, result) => {
    if (root.source.input.file?.endsWith('tokens.css') === true) { return; }
    root.walkDecls((declaration) => {
      if (!/^(border|outline)(-|$)/.test(declaration.prop) || declaration.prop.includes('radius') || declaration.prop.includes('width') || declaration.prop.includes('style') || declaration.prop.includes('offset')) { return; }
      if (stateTokens.test(declaration.value)) { stylelint.utils.report({ ruleName: edgesRule, result, node: declaration, message: `${declaration.prop} must not carry a state colour; tint the ground through data-tone` }); }
    });
  }),
  stylelint.createPlugin(focusRule, (controls) => (root, result) => {
    if (root.source.input.file?.endsWith('app.css') !== true) { return; }
    const covered = new Set();
    root.walkRules((rule) => {
      if (!rule.selector.includes(':focus-visible') || !rule.nodes.some((node) => node.type === 'decl' && node.prop === 'outline' && node.value !== 'none')) { return; }
      for (const control of controls) { if (rule.selector.includes(control)) { covered.add(control); } }
    });
    for (const control of controls) {
      if (!covered.has(control)) { stylelint.utils.report({ ruleName: focusRule, result, node: root, message: `Missing shared focus-visible outline for ${control}` }); }
    }
  }),
  stylelint.createPlugin(motionRule, () => (root, result) => {
    root.walkDecls((declaration) => {
      const invalidTransition = declaration.prop === 'transition' && declaration.value.split(',').some((part) => !/^(transform|opacity)\s/.test(part.trim()));
      const invalidProperty = declaration.prop === 'transition-property' && declaration.value.split(',').some((part) => !['transform', 'opacity', 'none'].includes(part.trim()));
      let parent = declaration.parent;
      while (parent && parent.type !== 'atrule') { parent = parent.parent; }
      const invalidKeyframe = parent?.name.endsWith('keyframes') && !['transform', 'opacity'].includes(declaration.prop);
      if (invalidTransition || invalidProperty || invalidKeyframe) { stylelint.utils.report({ ruleName: motionRule, result, node: declaration, message: 'Motion may change transform and opacity only' }); }
    });
  }),
  stylelint.createPlugin(tokensRule, () => (root, result) => {
    if (root.source.input.file?.endsWith('tokens.css') === true) { return; }
    root.walkDecls((declaration) => {
      if (declaration.prop.startsWith('--') || !tokenProps.test(declaration.prop)) { return; }
      if (declaration.parent?.type === 'atrule' && declaration.parent.name === 'font-face') { return; }
      const value = declaration.value.trim().toLowerCase();
      if (value.includes('var(') || value.includes('url(') || keywords.has(value)) { return; }
      stylelint.utils.report({ ruleName: tokensRule, result, node: declaration, message: `${declaration.prop} must use a token from tokens.css` });
    });
  }),
];

export default {
  plugins,
  rules: {
    'color-no-hex': true,
    'color-named': 'never',
    'function-disallowed-list': ['rgb', 'rgba', 'hsl', 'hsla', 'oklch', 'color-mix'],
    'unit-disallowed-list': ['px', 'rem', 'pt'],
    [tokensRule]: true,
    [focusRule]: interactive,
    [motionRule]: true,
    [edgesRule]: true,
    [dashRule]: true,
  },
  overrides: [{ files: ['src/styles/tokens.css'], rules: { 'color-no-hex': null, 'color-named': null, 'function-disallowed-list': null, 'unit-disallowed-list': null } }],
};
