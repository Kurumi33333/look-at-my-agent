import React from "react";
import ReactDOM from "react-dom/client";
import { createHashRouter, RouterProvider } from "react-router-dom";
import App from "./App";
import Settings from "./routes/Settings";
import Sessions from "./routes/Sessions";
import "./index.css";

// hash 路由：WebView2 以本地文件加载时不需要服务端路由
const router = createHashRouter([
  { path: "/", element: <App /> },
  { path: "/settings", element: <Settings /> },
  { path: "/sessions/:id", element: <Sessions /> },
]);

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <RouterProvider router={router} />
  </React.StrictMode>,
);
