//! Apps with their own official MCP server and sign-in page. SuperBot connects to these
//! directly, with nobody in between. For apps that aren't here, see composio.rs.
//!
//! An app belongs here if its server lets new programs register themselves (RFC 7591).

pub struct Entry {
    /// As in `mcp__<name>__...`.
    pub name: &'static str,
    pub title: &'static str,
    pub url: &'static str,
    pub about: &'static str,
}

const fn e(name: &'static str, title: &'static str, url: &'static str, about: &'static str) -> Entry {
    Entry { name, title, url, about }
}

pub const APPS: [Entry; 61] = [
    e("notion", "Notion", "https://mcp.notion.com/mcp", "Pages, databases, and wikis"),
    e("trello", "Trello", "https://mcp.trello.com/v1", "Boards and cards"),
    e("todoist", "Todoist", "https://ai.todoist.net/mcp", "Tasks and projects"),
    e("linear", "Linear", "https://mcp.linear.app/mcp", "Issues and projects"),
    e("atlassian", "Jira and Confluence", "https://mcp.atlassian.com/v2/mcp", "Atlassian issues and pages"),
    e("canva", "Canva", "https://mcp.canva.com/mcp", "Designs"),
    e("dropbox", "Dropbox", "https://mcp.dropbox.com/mcp", "Files"),
    e("airtable", "Airtable", "https://mcp.airtable.com/mcp", "Tables and records"),
    e("calendly", "Calendly", "https://mcp.calendly.com", "Meeting bookings"),
    e("fastmail", "Fastmail", "https://api.fastmail.com/mcp", "Email, calendar, and contacts"),
    e("evernote", "Evernote", "https://mcp.evernote.com/mcp", "Notes"),
    e("ticktick", "TickTick", "https://mcp.ticktick.com", "Tasks and habits"),
    e("clickup", "ClickUp", "https://mcp.clickup.com/mcp", "Tasks and docs"),
    e("monday", "monday.com", "https://mcp.monday.com/mcp", "Boards and work tracking"),
    e("basecamp", "Basecamp", "https://mcp.basecamp.com/mcp", "Projects and messages"),
    e("miro", "Miro", "https://mcp.miro.com/", "Whiteboards"),
    e("mural", "Mural", "https://mcp-canvas.mural.co/mcp", "Whiteboards"),
    e("coda", "Coda", "https://coda.io/apis/mcp", "Docs and tables"),
    e("craft", "Craft", "https://mcp.craft.do/my/mcp", "Documents"),
    e("gitbook", "GitBook", "https://mcp.gitbook.com/mcp", "Documentation"),
    e("akiflow", "Akiflow", "https://mcp.akiflow.com/mcp", "Tasks and calendar"),
    e("granola", "Granola", "https://mcp.granola.ai/mcp", "Meeting notes"),
    e("otter", "Otter", "https://mcp.otter.ai/mcp", "Meeting transcripts"),
    e("fireflies", "Fireflies", "https://api.fireflies.ai/mcp", "Meeting transcripts"),
    e("fathom", "Fathom", "https://api.fathom.ai/mcp", "Meeting recordings"),
    e("krisp", "Krisp", "https://mcp.krisp.ai/mcp", "Meeting notes"),
    e("circleback", "Circleback", "https://circleback.ai/api/mcp", "Meeting notes"),
    e("monarch", "Monarch", "https://api.monarch.com/mcp", "Household budget and accounts"),
    e("robinhood", "Robinhood", "https://agent.robinhood.com/mcp/trading", "Positions and trades"),
    e("coinbase", "Coinbase", "https://agents.coinbase.com/mcp", "Crypto balances and trades"),
    e("etoro", "eToro", "https://mcp.public-api.etoro.com/mcp", "Portfolio and trades"),
    e("paypal", "PayPal", "https://mcp.paypal.com/mcp", "Invoices and payments"),
    e("stripe", "Stripe", "https://mcp.stripe.com", "Payments and customers"),
    e("square", "Square", "https://mcp.squareup.com/mcp", "Orders, payments, and catalog"),
    e("mercury", "Mercury", "https://mcp.mercury.com/mcp", "Business banking"),
    e("brex", "Brex", "https://api.brex.com/mcp", "Cards and expenses"),
    e("plaid", "Plaid", "https://api.dashboard.plaid.com/mcp/sse", "Plaid dashboard, for developers"),
    e("beehiiv", "beehiiv", "https://mcp.beehiiv.com/mcp", "Newsletters"),
    e("mailerlite", "MailerLite", "https://mcp.mailerlite.com/mcp", "Newsletters"),
    e("klaviyo", "Klaviyo", "https://mcp.klaviyo.com/mcp", "Email marketing"),
    e("buffer", "Buffer", "https://mcp.buffer.com/mcp", "Social media posts"),
    e("webflow", "Webflow", "https://mcp.webflow.com/mcp", "Websites"),
    e("wix", "Wix", "https://mcp.wix.com/mcp", "Websites and stores"),
    e("intercom", "Intercom", "https://mcp.intercom.com/mcp", "Customer conversations"),
    e("attio", "Attio", "https://mcp.attio.com/mcp", "CRM"),
    e("apollo", "Apollo", "https://mcp.apollo.io/mcp", "Sales leads"),
    e("ahrefs", "Ahrefs", "https://api.ahrefs.com/mcp/mcp", "SEO data"),
    e("zapier", "Zapier", "https://mcp.zapier.com/api/v1/connect", "Actions in thousands of other apps"),
    e("ifttt", "IFTTT", "https://ifttt.com/mcp", "Applets and smart home"),
    e("make", "Make", "https://mcp.make.com/v2", "Automations"),
    e("gitlab", "GitLab", "https://gitlab.com/api/v4/mcp", "Code, issues, and merge requests"),
    e("sentry", "Sentry", "https://mcp.sentry.dev/mcp", "Errors"),
    e("posthog", "PostHog", "https://mcp.posthog.com/mcp", "Product analytics"),
    e("mixpanel", "Mixpanel", "https://mcp.mixpanel.com/mcp", "Product analytics"),
    e("amplitude", "Amplitude", "https://mcp.amplitude.com/mcp", "Product analytics"),
    e("revenuecat", "RevenueCat", "https://mcp.revenuecat.ai/mcp", "App subscriptions"),
    e("supabase", "Supabase", "https://mcp.supabase.com/mcp", "Databases"),
    e("neon", "Neon", "https://mcp.neon.tech/mcp", "Databases"),
    e("cloudflare", "Cloudflare", "https://mcp.cloudflare.com/mcp", "Sites, DNS, and Workers"),
    e("netlify", "Netlify", "https://netlify-mcp.netlify.app/mcp", "Sites and deploys"),
    e("railway", "Railway", "https://mcp.railway.com", "Servers and deploys"),
];

pub fn find(name: &str) -> Option<&'static Entry> {
    APPS.iter().find(|a| a.name == name)
}

/// True if this saved app came from the list, not typed in by the user.
pub fn has(name: &str, url: &str) -> bool {
    // Saved addresses are normalized, so `https://a.b` becomes `https://a.b/`.
    find(name).is_some_and(|a| reqwest::Url::parse(a.url).is_ok_and(|u| u.as_str() == url))
}

#[cfg(test)]
mod tests {
    #[test]
    fn entries_are_valid() {
        let mut seen = std::collections::HashSet::new();
        for a in super::APPS {
            assert!(seen.insert(a.name), "{} is there twice", a.name);
            assert!(a.name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()), "{}", a.name);
            assert!(a.url.starts_with("https://"));
            assert!(super::has(a.name, reqwest::Url::parse(a.url).unwrap().as_str()));
        }
    }
}
