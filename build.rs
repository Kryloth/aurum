fn main() {
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("icons/icon.ico");
        res.set("ProductName", "Aurum — Gold Trading Desk");
        res.set("FileDescription", "Native Gold (XAUUSD) Trading Cockpit & Discipline Engine");
        let _ = res.compile();
    }
}
