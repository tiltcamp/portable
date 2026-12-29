/** What someone has to do in each service that only lets in apps it knows. */
export interface OwnAppGuide {
  page: string;
  steps: string[];
  /** Whether they have to tell it Portable's address. */
  back: boolean;
  note: string;
}

export const GUIDES: Record<string, OwnAppGuide> = {
  google: {
    page: "https://console.cloud.google.com/auth/overview/personal?apis=ws,wsmcp,tasksmcp&clientType=desktop&isAgent=true",
    steps: [
      "Check that you're signed in with the Google account you want your apps to use.",
      "Choose “Create a new project”, and call it Portable.",
      "Name the client Portable too. Leave the other choices as they are, agree to Google's policy and continue.",
      "Copy the client ID and client secret it shows you.",
    ],
    back: false,
    note: "You do this once for all of Google. Only your account can use what you make here. If your account is from work or school, its administrator may have to allow it.",
  },
  asana: {
    page: "https://app.asana.com/0/my-apps",
    steps: [
      "Choose “Create new app”, call it Portable, and pick “MCP app”.",
      "Under “OAuth”, add the redirect URL below.",
      "Under “Manage distribution”, choose the workspaces to use it in, and save.",
      "Copy the client ID and client secret.",
    ],
    back: true,
    note: "",
  },
  hubspot: {
    page: "https://app.hubspot.com/l/mcp-auth-apps/",
    steps: ["Choose “Create MCP connector”, and call it Portable.", "Give it the redirect URL below, and create it.", "Copy the client ID and client secret."],
    back: true,
    note: "",
  },
  box: {
    page: "https://app.box.com/master",
    steps: [
      "Choose “Integrations”, search for “Box MCP server”, and choose “Configure”.",
      "Choose “Add Integration Credentials”, and call it Portable.",
      "Give it the redirect URL below, and choose what it may do.",
      "Copy the client ID and client secret.",
    ],
    back: true,
    note: "Only an administrator of your company's Box can do this.",
  },
};

/** Google offers both as a file, whose contents do as well. */
export function fromFile(text: string) {
  try {
    const { installed, web } = JSON.parse(text);
    const { client_id: id, client_secret: secret } = installed ?? web;
    return id && secret ? { id: String(id), secret: String(secret) } : null;
  } catch {
    return null;
  }
}
