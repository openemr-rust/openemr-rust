<?php
namespace League\OAuth2\Server\Entities { interface ScopeEntityInterface {} }
namespace League\OAuth2\Server\Entities\Traits {
  trait EntityTrait { protected $identifier; public function getIdentifier(){return $this->identifier;} public function setIdentifier($i){$this->identifier=$i;} }
  trait ScopeTrait {}
}
namespace {
$d = $argv[1].'/src/Common/Auth/OpenIDConnect/Entities/';
require $d.'ScopePermissionObject.php'; require $d.'ScopeEntity.php'; require $d.'ResourceScopeEntityList.php';
use OpenEMR\Common\Auth\OpenIDConnect\Entities\{ScopeEntity, ResourceScopeEntityList};
$corpus = json_decode($argv[2], true); $sets = json_decode($argv[3], true);
$parsed = [];
foreach ($corpus as $s) {
  try { $e = ScopeEntity::createFromString($s); $p = $e->getPermissions();
    $parsed[$s] = ['ok'=>true,'context'=>$e->getContext(),'resource'=>$e->getResource(),'operation'=>$e->getOperation(),'key'=>$e->getScopeLookupKey(),'rps'=>$e->isResourcePermissionScope(),'perm'=>$p->getPermissionsAsArray(),'hasConstraints'=>$e->hasConstraints(),'constraints'=>(object) $p->getConstraints()];
  } catch (\InvalidArgumentException $x) { $parsed[$s] = ['ok'=>false,'error'=>$x->getMessage()]; }
}
$grants = []; $contains = [];
foreach ($sets as $i => $set) {
  $byKey = [];
  foreach ($set as $s) { $e = ScopeEntity::createFromString($s); $byKey[$e->getScopeLookupKey()][] = $e; }
  foreach ($corpus as $s) {
    if (!$parsed[$s]['ok']) continue;
    $e = ScopeEntity::createFromString($s); $k = $e->getScopeLookupKey();
    $list = isset($byKey[$k]) ? new ResourceScopeEntityList($k, $byKey[$k]) : null;
    $grants[] = [$i, $s, $list?->grantsScope($e) ?? false];
    $contains[] = [$i, $s, $list?->containsScope($e) ?? false];
  }
}
echo json_encode(['parsed'=>$parsed,'groups'=>$sets,'grants'=>$grants,'contains'=>$contains], JSON_PRETTY_PRINT|JSON_UNESCAPED_SLASHES);
}
