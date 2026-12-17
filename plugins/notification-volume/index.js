// @description Scales Discord notification and sound effect volume
// @version 0.1.0
// @author Raven
// @platform desktop
// @enabled false

const settings = raven.settings.define({
  volume: {
    type: "number",
    title: "Sound volume (%)",
    description: "Scales Discord notification and sound effect volume (0-100)",
    min: 0,
    max: 100,
    default: 50,
  },
});
const clamped = Math.max(0, Math.min(100, Math.round(Number(settings.volume) || 50)));
raven.ui.soundVolume(clamped);
