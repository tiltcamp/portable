import { mount } from "svelte";
import App from "./App.svelte";
import "./styles/font.css";
import "./styles/base.css";
import "./styles/prose.css";

mount(App, { target: document.getElementById("app")! });
