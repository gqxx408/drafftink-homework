import { createApp } from 'vue'
import App from './App.vue'
import router from './router'
import VxeTable from 'vxe-table'
import 'vxe-table/lib/style.css'
import './styles.css'

const app = createApp(App)
app.use(router)
app.use(VxeTable)
app.mount('#app')
