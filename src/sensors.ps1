$ErrorActionPreference='Stop'
[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false)
[Threading.Thread]::CurrentThread.CurrentCulture=[Globalization.CultureInfo]::InvariantCulture
[void][Reflection.Assembly]::LoadFrom((Join-Path ([Environment]::CurrentDirectory) 'LibreHardwareMonitorLib.dll'))
$c=New-Object LibreHardwareMonitor.Hardware.Computer
$c.IsCpuEnabled=$true
$c.IsGpuEnabled=$true
$c.Open()
function val($h,$type,$pattern,$mode='Maximum'){
 $s=@($h.Sensors | Where-Object { $_.SensorType.ToString() -eq $type -and $_.Name -match $pattern -and $null -ne $_.Value })
 if($s.Count){return [math]::Round(($s | Measure-Object -Property Value -Maximum -Average).$mode,1)}
 return '-'
}
try {
 while($true){
 $cpu='-|-|-|-'
 $g=@()
 foreach($h in $c.Hardware){
 $h.Update()
 if($h.HardwareType.ToString() -eq 'Cpu'){
 $t=val $h Temperature 'Package|Tctl|Tdie'
 if($t -eq '-'){$t=val $h Temperature 'Core'}
 $cpu=@((val $h Load '^CPU Total$'),$t,(val $h Clock 'Core' Average),(val $h Power 'Package')) -join '|'
 }elseif($h.HardwareType.ToString() -like 'Gpu*'){
 $g+=(@($h.Name,(val $h Load '^GPU Core$|^D3D 3D$'),(val $h Temperature '^GPU Core$|^GPU Temperature$'),(val $h Clock '^GPU Core$'),(val $h Power 'Package|Board|Total|^GPU Power$'),(val $h SmallData 'Memory Used|Dedicated Used'),(val $h Fan 'Fan')) -join '|')
 }}
 [Console]::WriteLine($cpu+'|'+($g -join '|'))
 Start-Sleep -Milliseconds 1000
 }
}finally{$c.Close()}
