import { createElement } from 'react';
import { createRoot } from 'react-dom/client';
import { DecisionAnswer } from '../../src/components/DecisionAnswer';
import { en } from '../../src/strings/en';

const t = en.decisionAnswer;
for (const [width, height] of [[1366, 768], [390, 844]] as const) {
  it(`shows the correction control at ${String(width)} pixels`, () => {
    cy.viewport(width, height);
    cy.visit('/');
    cy.document().then((doc) => {
      const main = doc.createElement('main');
      main.className = 'tab-body';
      doc.body.replaceChildren(main);
      createRoot(main).render(createElement(DecisionAnswer, {
        choices: ['yes', 'no', 'instead', 'not_sure'], reasons: ['wrong_direction', 'other'], onAnswer: cy.stub(),
      }));
    });
    cy.contains('button', t.choices.instead).click();
    cy.get('select').select('wrong_direction');
    cy.contains('label', t.value).find('input').type('Pump outlet');
    cy.contains('button', t.send).should('be.enabled');
    cy.document().then((doc) => {
      expect(doc.documentElement.scrollWidth).to.be.at.most(doc.documentElement.clientWidth);
      return doc.fonts.ready;
    });
    cy.screenshot(`decision-answer.built-instead-${String(width)}x${String(height)}-light`, { capture: 'viewport', overwrite: true });
  });
}
