// @description Changes Phoenix's accent color using theme variables
// @version 0.1.0
// @author Raven
// @platform desktop
// @enabled false

function applyTheme() {
  if (!raven.themes?.supported()) return;

  const accent = /^#[0-9a-f]{6}$/i.test(settings.accentColor)
    ? settings.accentColor
    : "#5865f2";
  raven.themes.setCss(`:root { --accent-color: ${accent}; }`);
}

const settings = raven.settings.define({
  accentColor: {
    type: "text",
    title: "Accent color",
    description: "Six-digit hexadecimal color, for example #5865f2",
    default: "#5865f2",
    onChange: applyTheme,
  },
});

applyTheme();
raven.onUnload(() => raven.themes?.clear());
