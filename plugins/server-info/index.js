// @description Shows server details available to your account
// @version 0.1.0
// @author Raven
// @permissions discord
// @platform desktop
// @enabled false

raven.ui.addMenuAction?.({
  target: "guild",
  label: "View server details",
  onPress: async (context) => {
    const guildId = context.guildId || context.id;
    if (!guildId) return;

    try {
      const response = await raven.discord.get("/guilds/" + encodeURIComponent(guildId));
      if (!response.ok) {
        raven.ui.toast("Server details are unavailable for this account.");
        return;
      }

      const guild = await response.json();
      const details = {
        name: guild.name,
        id: guild.id,
        description: guild.description,
        owner_id: guild.owner_id,
        member_count: guild.approximate_member_count ?? guild.member_count,
        features: guild.features,
      };
      await raven.ui.showSheet({
        title: "Server details",
        text: JSON.stringify(details, null, 2),
        monospace: true,
      });
    } catch (error) {
      raven.log.warn("Could not load server details", String(error));
      raven.ui.toast("Could not load server details.");
    }
  },
});
