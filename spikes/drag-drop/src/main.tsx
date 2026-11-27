import { createRoot } from "react-dom/client";
import App from "./App";
import "./styles.css";

// No StrictMode: its double-run effects would register the native drop listener twice and log twice.
createRoot(document.getElementById("root")!).render(<App />);
