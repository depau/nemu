package eu.depau.nemu

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay

/** A headset can follow this device, or be plugged in and out independently. */
@Composable
fun HeadsetSwitch(entry: Entry, pages: Pages, store: Store, radio: Boolean = true) {
    val device by produceState(store.device().headset, store) {
        while (true) {
            delay(1000)
            value = store.device().headset
        }
    }
    Column(Modifier.fillMaxWidth().padding(16.dp, 8.dp), Arrangement.spacedBy(8.dp)) {
        FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
            Text("Headset", style = MaterialTheme.typography.bodyLarge)
            Dim(if ((entry.headset ?: device) == true) "Connected" else "Not connected")
        }
        SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
            val choices = listOf(null, true, false)
            for ((i, choice) in choices.withIndex()) SegmentedButton(
                entry.headset == choice,
                { pages.work(null, FAILED) { store.change(entry.copy(headset = choice)) } },
                SegmentedButtonDefaults.itemShape(i, choices.size),
                modifier = Modifier.semantics {
                    contentDescription = when (choice) { null -> "Follow this device"; true -> "Connected"; false -> "Not connected" }
                },
            ) { Text(when (choice) { null -> "Auto"; true -> "In"; false -> "Out" }) }
        }
        if (radio && (entry.headset ?: device) != true) Dim("The FM radio needs a headset.")
    }
}
